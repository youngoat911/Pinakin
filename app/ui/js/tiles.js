// Capture tiles, shared by Home and Gallery: a lazy thumbnail, the name,
// size and source, a menu, and keyboard control of the whole grid.

import { call, fileSrc } from './api.js';
import { copyImage, copyPath, deleteCapture, openElsewhere, showInFolder } from './actions.js';
import { icon } from './icons.js';
import { badge, button, formatBytes, h, openMenu } from './ui.js';
import { openViewer } from './viewer.js';

// ---------- Thumbnails ----------

const thumbs = new Map();

function thumbnailFor(item) {
  const key = `${item.path}|${item.modified}|${item.size_bytes}`;
  if (!thumbs.has(key)) {
    thumbs.set(key, call('thumbnail', { path: item.path }).then(fileSrc));
    if (thumbs.size > 600) thumbs.delete(thumbs.keys().next().value);
  }
  return thumbs.get(key);
}

let observer = null;

function observe(el) {
  if (!observer) {
    observer = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        observer.unobserve(entry.target);
        entry.target.loadThumb?.();
      }
    }, { root: document.getElementById('main'), rootMargin: '300px 0px' });
  }
  observer.observe(el);
}

function thumb(item) {
  const recording = item.kind === 'recording';
  const fallback = icon(recording ? 'record' : 'gallery');
  const el = h('div', { class: 'thumb' }, fallback);
  if (recording) el.append(h('span', { class: 'play', 'aria-hidden': 'true' }, icon('play')));
  const ext = String(item.path).split('.').pop().toUpperCase();
  el.append(h('span', { class: 'kind', 'aria-hidden': 'true', text: ext }));
  el.loadThumb = () => {
    thumbnailFor(item).then((src) => {
      const img = h('img', { alt: '', src, decoding: 'async', draggable: 'false' });
      img.addEventListener('load', () => fallback.replaceWith(img), { once: true });
    }).catch(() => {
      // No thumbnail: the icon stays.
    });
  };
  observe(el);
  return el;
}

// ---------- Tiles ----------

/** What the tile says under the name. */
export function details(item) {
  const size = formatBytes(item.size_bytes);
  if (item.kind === 'recording') return `Recording · ${size}`;
  return item.width && item.height ? `${item.width}×${item.height} · ${size}` : size;
}

function sourceBadge(item) {
  if (!item.source) return null;
  return item.source.agent ? badge('accent', item.source.name) : badge('', 'you');
}

function sourceWords(item) {
  if (!item.source) return '';
  return item.source.agent ? `, by ${item.source.name}` : ', by you';
}

/** A tile for `item`. */
export function tile(item) {
  const el = h('div', {
    class: 'tile', role: 'listitem', tabindex: '-1',
    'aria-label': `${item.name}, ${details(item)}${sourceWords(item)}`,
    dataset: { key: `tile:${item.path}`, path: item.path },
  },
  thumb(item),
  h('div', { class: 'info' },
    h('div', { class: 'strong truncate', text: item.name, title: item.name }),
    h('div', { class: 'meta' }, h('span', { class: 'caption truncate grow', text: details(item) }), sourceBadge(item))),
  button({
    kind: 'ghost', small: true, iconOnly: true, icon: 'more', label: `More actions for ${item.name}`,
    class: 'btn btn-ghost small icon-only more', tabindex: '-1',
  }));
  el.item = item;
  return el;
}

/** The actions on one capture. */
export function menuFor(item, tileEl, at, items = [item]) {
  tileEl.classList.add('menu-open');
  const screenshot = item.kind === 'screenshot';
  openMenu([
    { label: 'Open', icon: item.kind === 'recording' ? 'play' : 'gallery', keys: 'Enter', run: () => openViewer(item, items) },
    screenshot ? { label: 'Copy image', icon: 'copy', keys: 'Ctrl+C', run: () => copyImage(item.path) } : null,
    { label: 'Copy path', icon: 'copy', keys: screenshot ? 'Ctrl+Shift+C' : 'Ctrl+C', run: () => copyPath(item.path) },
    { label: 'Show in folder', icon: 'folder', run: () => showInFolder(item.path) },
    { label: 'Open in another app', icon: 'external', run: () => openElsewhere(item.path) },
    '-',
    { label: 'Delete…', icon: 'trash', keys: 'Del', danger: true, run: () => deleteCapture(item) },
  ].filter(Boolean), { ...at, label: item.name, onClose: () => tileEl.classList.remove('menu-open') });
}

/**
 * Makes `grid` a list of tiles you can walk with the arrow keys: one tile
 * is in the tab order, Enter opens, the Menu key or Shift+F10 shows the
 * actions, Delete deletes, Ctrl+C copies. `items` lists what the viewer
 * can step through; by default, the tiles.
 */
export function tileGrid(label, items) {
  const grid = h('div', {
    class: 'tiles', role: 'list', 'aria-label': label,
    'aria-description': 'Arrow keys move. Enter opens. Shift+F10 shows more actions.',
  });

  const tiles = () => [...grid.querySelectorAll('.tile')];
  const all = items ?? (() => tiles().map((t) => t.item));
  const columns = () => getComputedStyle(grid).gridTemplateColumns.split(' ').filter(Boolean).length || 1;

  grid.roving = () => {
    const list = tiles();
    if (!list.length) return;
    if (!list.some((t) => t.tabIndex === 0)) list[0].tabIndex = 0;
  };

  grid.addEventListener('focusin', (e) => {
    const t = e.target.closest('.tile');
    if (!t) return;
    for (const other of tiles()) other.tabIndex = other === t ? 0 : -1;
  });

  grid.addEventListener('click', (e) => {
    const t = e.target.closest('.tile');
    if (!t) return;
    if (e.target.closest('.more')) menuFor(t.item, t, { anchor: e.target.closest('.more') }, all());
    else openViewer(t.item, all());
  });

  grid.addEventListener('contextmenu', (e) => {
    const t = e.target.closest('.tile');
    if (!t) return;
    e.preventDefault();
    t.focus({ preventScroll: true });
    menuFor(t.item, t, { x: e.clientX, y: e.clientY }, all());
  });

  grid.addEventListener('keydown', (e) => {
    const t = e.target.closest('.tile');
    if (!t || e.target !== t) return;
    const list = tiles();
    const i = list.indexOf(t);
    const move = (j) => { e.preventDefault(); list[Math.max(0, Math.min(list.length - 1, j))]?.focus(); };
    const ctrl = e.ctrlKey || e.metaKey;
    switch (e.key) {
      case 'ArrowRight': return move(i + 1);
      case 'ArrowLeft': return move(i - 1);
      case 'ArrowDown': return move(i + columns());
      case 'ArrowUp': return move(i - columns());
      case 'Home': return move(0);
      case 'End': return move(list.length - 1);
      case 'Enter':
      case ' ':
        e.preventDefault();
        return openViewer(t.item, all());
      case 'Delete':
        e.preventDefault();
        return deleteCapture(t.item);
      case 'ContextMenu': {
        e.preventDefault();
        const r = t.getBoundingClientRect();
        return menuFor(t.item, t, { x: r.left + 24, y: r.top + 48 }, all());
      }
      case 'F10':
        if (e.shiftKey) {
          e.preventDefault();
          const r = t.getBoundingClientRect();
          menuFor(t.item, t, { x: r.left + 24, y: r.top + 48 }, all());
        }
        return undefined;
      case 'c':
      case 'C':
        if (!ctrl) return undefined;
        e.preventDefault();
        if (e.shiftKey || t.item.kind !== 'screenshot') return copyPath(t.item.path);
        return copyImage(t.item.path);
      default:
        return undefined;
    }
  });

  return grid;
}
