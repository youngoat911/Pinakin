// The viewer (D117): one capture at a time over the whole window, with the
// others a key press away. Rust checks each path before the page gets
// something to show (`view_capture`).

import { copyImage, deleteCapture, openElsewhere, showInFolder } from './actions.js';
import { call, errorText, fileSrc } from './api.js';
import { openDrawing } from './draw.js';
import { icon } from './icons.js';
import { isCompact, setCompact } from './layout.js';
import { loadCaptures, state } from './store.js';
import { button, closeMenu, fill, formatBytes, h, toast } from './ui.js';

let open = null; // { el, close, small, drawing() }

/** Closes the viewer, if it is open. `stay` keeps the full window (D122). */
export function closeViewer(stay = false) {
  open?.close(stay);
}

/** Whether a drawing is open, which navigating away would lose. */
export const isDrawing = () => Boolean(open?.drawing());

/** Opens the capture at `path`, for messages that only know its path. */
export async function viewCapture(path) {
  if (open?.drawing() && !(await open.drawing().leave())) return;
  const find = () => state.captures.find((c) => c.path === path);
  if (!find()) await loadCaptures();
  const recording = /\.mp4$/.test(path);
  const isExport = /\.gif$/.test(path);
  const kind = recording ? 'recording' : isExport ? 'export' : 'screenshot';
  const item = find() ?? { path, name: path.split('/').pop(), kind };
  openViewer(item, find() ? state.captures : [item]);
}

/** Shows `item`; the arrows step through `items`. */
export function openViewer(item, items) {
  // The small window grows for the viewer, and shrinks back after it.
  const small = open ? open.small : isCompact();
  closeViewer(true);
  closeMenu(false);
  setCompact(false);
  const app = document.querySelector('.app');
  const returnTo = document.activeElement;
  let list = [...items];
  let at = Math.max(0, list.findIndex((c) => c.path === item.path));

  const name = h('h2', { class: 'truncate', id: 'viewer-name' });
  const info = h('p', { class: 'caption truncate', 'aria-live': 'polite' });
  const act = (label, glyph, run) => button({ kind: 'ghost', iconOnly: true, icon: glyph, label, onClick: run });
  let drawing = null; // the open drawing (`draw.js`)
  const draw = act('Draw or crop (D)', 'pen', startDrawing);
  const copy = act('Copy image (Ctrl+C)', 'copy', () => copyImage(list[at].path));
  const closeButton = act('Close (Esc)', 'close', close);
  const back = act('Previous (←)', 'back', () => step(-1));
  const next = act('Next (→)', 'next', () => step(1));
  back.classList.add('step');
  next.classList.add('step');
  const stage = h('div', { class: 'stage' });
  const toolsHost = h('div', { class: 'tools-host', hidden: true });

  const el = h('div', { class: 'viewer', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'viewer-name' },
    h('header', {},
      h('div', { class: 'stack grow' }, name, info),
      draw, copy,
      act('Show in folder', 'folder', () => showInFolder(list[at].path)),
      act('Open in another app', 'external', () => openElsewhere(list[at].path)),
      act('Delete… (Del)', 'trash', remove),
      closeButton),
    toolsHost,
    h('div', { class: 'body' }, back, stage, next));

  /** Stops a playing video and lets go of its file. */
  function clear() {
    const video = stage.querySelector('video');
    if (video) {
      video.pause();
      video.removeAttribute('src');
      video.load();
    }
    stage.replaceChildren();
  }

  function failed(why) {
    clear();
    fill(stage, h('div', { class: 'empty', role: 'alert' }, icon('alert'),
      h('h2', { text: 'Pinakin can’t show this one' }), h('p', { class: 'selectable', text: why }),
      button({ kind: 'secondary', icon: 'external', label: 'Open in another app', onClick: () => openElsewhere(list[at].path) })));
  }

  function describe(c, width, height, seconds) {
    const length = seconds ? `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}` : null;
    info.textContent = [
      width ? `${width}×${height}` : null, length,
      c.size_bytes ? formatBytes(c.size_bytes) : null,
      c.source?.agent ? `by ${c.source.name}` : null,
      list.length > 1 ? `${at + 1} of ${list.length}` : null,
    ].filter(Boolean).join(' · ');
  }

  async function show() {
    const c = list[at];
    const recording = c.kind === 'recording';
    const isScreenshot = c.kind === 'screenshot';
    clear();
    name.textContent = c.name;
    describe(c, c.width, c.height);
    copy.hidden = !isScreenshot;
    draw.hidden = !isScreenshot;
    draw.disabled = true; // until the image is there
    back.disabled = at === 0;
    next.disabled = at === list.length - 1;
    let source;
    try {
      source = await call('view_capture', { path: c.path });
    } catch (e) {
      if (open?.el === el && list[at] === c) failed(errorText(e));
      return;
    }
    // Closed, or already on another capture.
    if (open?.el !== el || list[at] !== c) return;
    const media = recording
      ? h('video', { controls: true, preload: 'metadata', 'aria-label': c.name })
      : h('img', { alt: c.name, draggable: 'false' });
    media.addEventListener(recording ? 'loadedmetadata' : 'load', () => {
      if (list[at] !== c) return;
      describe(c, media.videoWidth ?? media.naturalWidth, media.videoHeight ?? media.naturalHeight, media.duration);
      draw.disabled = false;
    });
    media.addEventListener('error', () => {
      if (media.isConnected && media.hasAttribute('src')) failed(recording ? 'The video didn’t load. The codec for it may be missing.' : 'The image didn’t load.');
    });
    stage.append(media);
    media.src = source.url ?? fileSrc(source.path);
  }

  function startDrawing() {
    const img = stage.querySelector('img');
    if (drawing || draw.disabled || !img) return;
    el.classList.add('drawing');
    toolsHost.hidden = false;
    drawing = openDrawing({
      stage, toolsHost, img, path: list[at].path,
      onEnd: () => {
        drawing = null;
        el.classList.remove('drawing');
        toolsHost.hidden = true;
        if (open?.el !== el) return;
        show();
        draw.focus();
      },
      onSaved: async (saved) => {
        toast('Saved as a new screenshot', { detail: `${saved.path.split('/').pop()}. The original is unchanged.` });
        await loadCaptures();
        if (open?.el === el) viewCapture(saved.path);
      },
    });
  }

  function step(by) {
    const to = at + by;
    if (to < 0 || to >= list.length) return;
    at = to;
    show();
    // A disabled button would drop the focus.
    if (!el.contains(document.activeElement) || document.activeElement.disabled) closeButton.focus();
  }

  async function remove() {
    const c = list[at];
    if (!(await deleteCapture(c)) || open?.el !== el) return;
    list = list.filter((x) => x !== c);
    if (!list.length) return close();
    at = Math.min(at, list.length - 1);
    show();
    closeButton.focus();
  }

  function onKey(e) {
    // The delete question and menus handle their own keys.
    if (e.defaultPrevented || document.querySelector('dialog[open], .menu')) return;
    if (drawing) return drawing.key(e);
    const inVideo = e.target.tagName === 'VIDEO';
    const ctrl = e.ctrlKey || e.metaKey;
    if (e.key === 'Escape') close();
    else if (e.key === 'ArrowLeft' && !inVideo) step(-1);
    else if (e.key === 'ArrowRight' && !inVideo) step(1);
    else if (e.key === 'Delete') remove();
    else if (e.key.toLowerCase() === 'd' && !ctrl && !e.altKey && !draw.hidden) startDrawing();
    else if (ctrl && e.key.toLowerCase() === 'c' && list[at].kind === 'screenshot') copyImage(list[at].path);
    else return;
    e.preventDefault();
  }

  function close(stay) {
    if (open?.el !== el) return;
    open = null;
    drawing?.end();
    document.removeEventListener('keydown', onKey);
    clear();
    el.remove();
    app.inert = false;
    if (small && stay !== true) setCompact(true);
    if (returnTo?.isConnected) returnTo.focus({ preventScroll: true });
  }

  open = { el, close, small, drawing: () => drawing };
  // The page behind can't be reached meanwhile. Toasts stay above.
  app.inert = true;
  document.body.append(el);
  document.addEventListener('keydown', onKey);
  closeButton.focus();
  show();
}
