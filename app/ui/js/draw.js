// Drawing on a screenshot in the viewer (D121, D142): a pen, a highlighter,
// text, arrows, rectangles, hiding an area, an eraser and a crop. What is
// drawn stays a list until it is saved or copied; then Rust blanks the hidden
// areas and puts a transparent picture of the rest over the original file.
// The page never reads the screenshot's own pixels.

import { call } from './api.js';
import { LINE_HEIGHT, between, font, measure, paint, touches } from './shapes.js';
import { button, confirmDialog, busy, fill, h, showError, toast } from './ui.js';
import { recall, remember } from './store.js';

const TOOLS = [
  { id: 'pen', label: 'Pen', key: 'p' },
  { id: 'marker', label: 'Highlighter', key: 'h' },
  { id: 'text', label: 'Text: click to type, drag to move', key: 't' },
  { id: 'arrow', label: 'Arrow', key: 'a' },
  { id: 'rect', label: 'Rectangle', key: 'r' },
  { id: 'hide', label: 'Hide an area', key: 'b' },
  { id: 'eraser', label: 'Eraser: removes whole marks', key: 'e' },
  { id: 'crop', label: 'Crop', key: 'c' },
];
const INKS = [['Red', '#e5262f'], ['Orange', '#f58a07'], ['Green', '#1f9d55'], ['Blue', '#2563eb'], ['Black', '#16181d'], ['White', '#ffffff']];
const COLORS = {
  pen: INKS,
  text: INKS,
  arrow: INKS,
  rect: INKS,
  marker: [['Yellow', '#ffe600'], ['Green', '#5cf03c'], ['Cyan', '#2ee6f6'], ['Pink', '#ff5cc8'], ['Orange', '#ff9d2e']],
};
// For text these are font sizes.
const WIDTHS = { pen: [3, 6, 12], marker: [14, 24, 40], text: [20, 32, 52], arrow: [4, 7, 12], rect: [3, 6, 12] };
const SIZE_NAMES = ['Thin', 'Medium', 'Thick'];
const TEXT_SIZE_NAMES = ['Small', 'Medium', 'Large'];
// Solid, so that nothing of what it covers is left.
const HIDE_COLOR = '#000000';
const DRAGGED = 4; // screen pixels, before a press on text is a move
const HINTS = {
  crop: 'Drag the edges or corners.',
  eraser: 'Click or drag over a mark to remove it.',
  hide: 'Drag over what nobody should see. It is painted out for good.',
};
const MIN_CROP = 8; // image pixels
const EDGES = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];

/**
 * Opens the tools over `img`, the screenshot at `path`, which `stage`
 * shows. `onSaved(capture)` runs after a save and `onEnd()` when the tools
 * close. Returns `{ key(event), leave(), end() }`.
 */
export function openDrawing({ stage, toolsHost, img, path, onSaved, onEnd }) {
  const [width, height] = [img.naturalWidth, img.naturalHeight];
  const whole = { x: 0, y: 0, width, height };
  // Strokes look alike on a small and a large screenshot.
  const thickness = Math.max(1, Math.max(width, height) / 1920);

  let tool = 'pen';
  const pick = { pen: 0, marker: 0, text: 0, arrow: 0, rect: 0, ...recall('drawColors', {}) };
  const size = { pen: 1, marker: 1, text: 1, arrow: 1, rect: 1, ...recall('drawSizes', {}) };
  // Every state so far; undo and redo move `at`.
  let history = [{ strokes: [], crop: null }];
  let at = 0;
  let savedAt = history[0]; // the state that needs no warning when leaving
  let live = null; // the stroke, shape, erasing or crop being dragged
  let editing = null; // the text being typed: { at, mark, el }
  let selected = null; // the text that a colour or size button changes
  let scale = 1;
  let ended = false;

  const now = () => history[at];
  const dirty = () => now() !== savedAt;

  // ---------- The picture ----------

  const layer = () => h('canvas', { width, height, 'aria-hidden': 'true' });
  const ink = layer();
  const wet = layer(); // the stroke being drawn
  const sheet = h('div', { class: 'sheet' });
  const shade = h('div', { class: 'shade', hidden: true }); // over what the crop leaves out
  const frame = h('div', { class: 'crop-frame', hidden: true }, EDGES.map((e) => h('span', { class: `handle ${e}`, dataset: { edge: e } })));
  const paper = h('div', { class: 'paper' }, sheet, frame);
  const returnImg = () => { img.removeAttribute('style'); };
  sheet.append(img, ink, wet, shade);
  fill(stage, paper);

  /** What the paper shows: all of it while cropping, else what is kept. */
  const view = () => (tool === 'crop' ? whole : now().crop ?? whole);

  function layout() {
    const v = view();
    const room = 28; // for the crop's handles
    scale = Math.min((stage.clientWidth - room) / v.width, (stage.clientHeight - room) / v.height, 1);
    if (!(scale > 0)) return;
    Object.assign(paper.style, { width: `${v.width * scale}px`, height: `${v.height * scale}px` });
    for (const el of [img, ink, wet]) {
      Object.assign(el.style, {
        width: `${width * scale}px`, height: `${height * scale}px`,
        left: `${-v.x * scale}px`, top: `${-v.y * scale}px`,
      });
    }
    placeEditor();
    frame.hidden = shade.hidden = tool !== 'crop';
    const c = (live?.kind === 'crop' ? live.rect : now().crop) ?? whole;
    for (const el of [frame, shade]) {
      Object.assign(el.style, {
        left: `${c.x * scale}px`, top: `${c.y * scale}px`,
        width: `${c.width * scale}px`, height: `${c.height * scale}px`,
      });
    }
  }

  function paintInk(ctx = ink.getContext('2d'), strokes = now().strokes) {
    ctx.clearRect(0, 0, width, height);
    // The text being typed shows in its own box.
    for (const [i, s] of strokes.entries()) if (i !== editing?.at || strokes !== now().strokes) paint(ctx, s);
  }

  const resize = new ResizeObserver(layout);
  resize.observe(stage);

  // ---------- History ----------

  function commit(change) {
    history = [...history.slice(0, at + 1), { ...now(), ...change }];
    at += 1;
    refresh();
  }
  function travel(by) {
    if (live || !history[at + by]) return;
    at += by;
    selected = null;
    refresh();
  }
  function refresh() {
    paintInk();
    layout();
    undo.disabled = at === 0;
    redo.disabled = at === history.length - 1;
    const same = !now().strokes.length && !now().crop;
    save.disabled = same;
  }

  // ---------- The pointer ----------

  function point(e) {
    const r = paper.getBoundingClientRect();
    const v = view();
    return { x: (e.clientX - r.left) / scale + v.x, y: (e.clientY - r.top) / scale + v.y };
  }

  function erase(p) {
    const left = live.strokes.filter((s) => !touches(s, p, 6 / scale));
    selected = null;
    if (left.length === live.strokes.length) return;
    live.strokes = left;
    paintInk(undefined, left);
  }

  /** The crop after dragging `edge` (or all of it) by `dx`, `dy`. */
  function cropped({ x, y, width: w, height: t }, edge, dx, dy) {
    const clamp = (n, lo, hi) => Math.max(lo, Math.min(hi, n));
    if (!edge) return { x: clamp(x + dx, 0, width - w), y: clamp(y + dy, 0, height - t), width: w, height: t };
    let [x0, y0, x1, y1] = [x, y, x + w, y + t];
    if (edge.includes('w')) x0 = clamp(x0 + dx, 0, x1 - MIN_CROP);
    if (edge.includes('e')) x1 = clamp(x1 + dx, x0 + MIN_CROP, width);
    if (edge.includes('n')) y0 = clamp(y0 + dy, 0, y1 - MIN_CROP);
    if (edge.includes('s')) y1 = clamp(y1 + dy, y0 + MIN_CROP, height);
    return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
  }

  /** Whole pixels, or `null` for the whole image. */
  function settled(r) {
    const [x, y] = [Math.round(r.x), Math.round(r.y)];
    const c = { x, y, width: Math.min(width - x, Math.round(r.width)), height: Math.min(height - y, Math.round(r.height)) };
    return c.width === width && c.height === height ? null : c;
  }

  // ---------- Text ----------

  /** The last text under `p`, or `null`. */
  function textAt(p) {
    const found = now().strokes.findLastIndex((s) => s.tool === 'text' && touches(s, p, 4 / scale));
    return found < 0 ? null : found;
  }

  function newMark(p) {
    return { tool: 'text', text: '', color: INKS[pick.text][1], size: WIDTHS.text[size.text] * thickness, x: p.x, y: p.y, width: 0, height: 0 };
  }

  function placeEditor() {
    if (!editing) return;
    const { el, mark } = editing;
    const v = view();
    const box = measure(ink.getContext('2d'), { ...mark, text: el.value });
    Object.assign(el.style, {
      left: `${(mark.x - v.x) * scale}px`, top: `${(mark.y - v.y) * scale}px`,
      width: `${(box.width + mark.size) * scale}px`, height: `${box.height * scale}px`,
      font: font(mark.size * scale), lineHeight: String(LINE_HEIGHT), color: mark.color,
    });
  }

  /** Types into the text at `index`, or into a new one at `p`. */
  function edit(index, p) {
    const mark = index === null ? newMark(p) : now().strokes[index];
    const el = h('textarea', { class: 'type', 'aria-label': 'Text on the picture', spellcheck: 'false', wrap: 'off' });
    el.value = mark.text;
    editing = { at: index, mark, el };
    paper.append(el);
    paintInk();
    placeEditor();
    el.addEventListener('input', () => {
      placeEditor();
      save.disabled = false;
    });
    el.addEventListener('blur', finishText);
    el.addEventListener('keydown', (e) => {
      // Typing never reaches the shortcuts.
      e.stopPropagation();
      if (e.isComposing) return;
      const ctrl = e.ctrlKey || e.metaKey;
      const saving = ctrl && e.key.toLowerCase() === 's';
      if (e.key !== 'Escape' && !saving && !(ctrl && e.key === 'Enter')) return;
      e.preventDefault();
      finishText();
      toolButtons[TOOLS.findIndex((t) => t.id === tool)].focus();
      if (saving) runSave();
    });
    el.focus();
  }

  /** Puts what was typed into the drawing. Emptied text is removed. */
  function finishText() {
    if (!editing) return;
    const { at: index, mark, el } = editing;
    editing = null; // removing the box blurs it, which comes back here
    const typed = el.value.trimEnd();
    el.remove();
    if (typed === mark.text) return refresh();
    const strokes = [...now().strokes];
    const done = { ...mark, text: typed, ...measure(ink.getContext('2d'), { ...mark, text: typed }) };
    if (index === null) strokes.push(done);
    else if (typed) strokes[index] = done;
    else strokes.splice(index, 1);
    selected = typed ? index ?? strokes.length - 1 : null;
    commit({ strokes });
  }

  /** Gives the selected text the chosen colour and size. */
  function restyle() {
    const old = tool === 'text' && selected !== null && now().strokes[selected];
    if (!old) return;
    const mark = { ...old, color: INKS[pick.text][1], size: WIDTHS.text[size.text] * thickness };
    const strokes = [...now().strokes];
    strokes[selected] = { ...mark, ...measure(ink.getContext('2d'), mark) };
    commit({ strokes });
  }

  stage.addEventListener('pointerdown', onDown);
  function onDown(e) {
    if (e.button !== 0 || live) return;
    // A press anywhere else finishes the text being typed.
    if (editing) {
      if (e.target !== editing.el) {
        e.preventDefault();
        finishText();
      }
      return;
    }
    const p = point(e);
    if (tool === 'crop') {
      const edge = e.target.dataset?.edge ?? null;
      if (!edge && e.target !== frame) return;
      const from = now().crop ?? whole;
      live = { kind: 'crop', edge, start: p, from, rect: from };
    } else if (!paper.contains(e.target)) {
      return;
    } else if (tool === 'eraser') {
      live = { kind: 'erase', strokes: now().strokes };
      erase(p);
    } else if (tool === 'text') {
      const index = textAt(p);
      live = { kind: 'text', index, start: p, to: p, moved: false };
    } else if (tool === 'rect' || tool === 'hide') {
      live = { kind: 'box', start: p, stroke: box(p, p) };
    } else {
      const stroke = { tool, color: COLORS[tool][pick[tool]][1], width: WIDTHS[tool][size[tool]] * thickness, points: [p] };
      live = { kind: 'stroke', stroke };
      // An arrow has no second endpoint until the pointer moves.
      if (tool !== 'arrow') paintWet();
    }
    e.preventDefault();
    try {
      stage.setPointerCapture(e.pointerId);
    } catch {
      // Not a live pointer (a synthetic event).
    }
  }

  function box(a, b) {
    const area = between(a, b, width, height);
    return tool === 'hide'
      ? { tool, color: HIDE_COLOR, ...area }
      : { tool, color: INKS[pick.rect][1], line: WIDTHS.rect[size.rect] * thickness, ...area };
  }

  function paintWet() {
    const ctx = wet.getContext('2d');
    ctx.clearRect(0, 0, width, height);
    paint(ctx, live.stroke);
  }

  /** The strokes with the dragged text where it is now. */
  function movedText({ index, start, to }) {
    const strokes = [...now().strokes];
    const s = strokes[index];
    strokes[index] = { ...s, x: s.x + to.x - start.x, y: s.y + to.y - start.y };
    return strokes;
  }

  stage.addEventListener('pointermove', onMove);
  function onMove(e) {
    if (!live) return;
    const p = point(e);
    if (live.kind === 'crop') {
      live.rect = cropped(live.from, live.edge, p.x - live.start.x, p.y - live.start.y);
      layout();
    } else if (live.kind === 'erase') {
      erase(p);
    } else if (live.kind === 'text') {
      live.to = p;
      live.moved ||= Math.hypot(p.x - live.start.x, p.y - live.start.y) * scale > DRAGGED;
      if (live.moved && live.index !== null) paintInk(undefined, movedText(live));
    } else if (live.kind === 'box') {
      live.stroke = box(live.start, p);
      paintWet();
    } else {
      // An arrow has two ends only.
      if (tool === 'arrow') live.stroke.points[1] = p;
      else live.stroke.points.push(p);
      paintWet();
    }
  }

  stage.addEventListener('pointerup', onUp);
  stage.addEventListener('pointercancel', onUp);
  function onUp() {
    if (!live) return;
    const done = live;
    live = null;
    if (done.kind === 'stroke' || done.kind === 'box') {
      wet.getContext('2d').clearRect(0, 0, width, height);
      const s = done.stroke;
      // A click makes no arrow or box.
      if (done.kind === 'box' ? !s.width || !s.height : s.tool === 'arrow' && !s.points[1]) return;
      commit({ strokes: [...now().strokes, s] });
    } else if (done.kind === 'text') {
      if (done.moved && done.index !== null) {
        selected = done.index;
        commit({ strokes: movedText(done) });
      } else {
        selected = done.index;
        edit(done.index, done.start);
      }
    } else if (done.kind === 'erase') {
      if (done.strokes !== now().strokes) commit({ strokes: done.strokes });
    } else {
      const crop = settled(done.rect);
      if (JSON.stringify(crop) === JSON.stringify(now().crop)) layout();
      else commit({ crop });
    }
  }

  // ---------- The tools ----------

  const toolButtons = TOOLS.map((t) => button({
    kind: 'ghost', iconOnly: true, icon: t.id, label: `${t.label} (${t.key.toUpperCase()})`,
    'aria-pressed': 'false', onClick: () => choose(t.id),
  }));
  const options = h('div', { class: 'row options' });
  const undo = button({ kind: 'ghost', iconOnly: true, icon: 'undo', label: 'Undo (Ctrl+Z)', onClick: () => travel(-1) });
  const redo = button({ kind: 'ghost', iconOnly: true, icon: 'redo', label: 'Redo (Ctrl+Shift+Z)', onClick: () => travel(1) });
  const copy = button({ kind: 'secondary', icon: 'copy', label: 'Copy', title: 'Copy the picture as it looks now (Ctrl+C)', onClick: runCopy });
  const save = button({ kind: 'primary', icon: 'check', label: 'Save', title: 'Save as a new screenshot (Ctrl+S)', onClick: runSave });
  const done = button({ kind: 'ghost', iconOnly: true, icon: 'close', label: 'Stop drawing (Esc)', onClick: () => leave() });
  fill(toolsHost, h('div', { class: 'tools', role: 'toolbar', 'aria-label': 'Drawing' },
    h('div', { class: 'row' }, toolButtons), options, h('span', { class: 'grow' }),
    h('div', { class: 'row' }, undo, redo, copy, save, done)));

  function choose(id) {
    if (live) return;
    finishText();
    selected = null;
    tool = id;
    stage.dataset.tool = id;
    const chosen = toolButtons[TOOLS.findIndex((t) => t.id === id)];
    for (const b of toolButtons) b.setAttribute('aria-pressed', String(b === chosen));
    // A tool chosen by its key takes the focus from the last one.
    if (toolButtons.includes(document.activeElement)) chosen.focus();
    renderOptions();
    layout();
  }

  function renderOptions() {
    if (!COLORS[tool]) {
      fill(options, h('span', { class: 'caption', text: HINTS[tool] }));
      return;
    }
    const setColor = (i) => { pick[tool] = i; remember('drawColors', pick); renderOptions(); restyle(); };
    const setSize = (i) => { size[tool] = i; remember('drawSizes', size); renderOptions(); restyle(); };
    if (!COLORS[tool][pick[tool]]) pick[tool] = 0;
    if (!WIDTHS[tool][size[tool]]) size[tool] = 1;
    const index = options.contains(document.activeElement) ? [...options.querySelectorAll('button')].indexOf(document.activeElement) : -1;
    fill(options,
      COLORS[tool].map(([name, color], i) => h('button', {
        class: 'swatch', type: 'button', title: name, 'aria-label': name, 'aria-pressed': String(i === pick[tool]),
        style: `--ink: ${color}`, onClick: () => setColor(i),
      })),
      h('span', { class: 'divider', 'aria-hidden': 'true' }),
      (tool === 'text' ? TEXT_SIZE_NAMES : SIZE_NAMES).map((name, i) => h('button', {
        class: 'nib', type: 'button', title: name, 'aria-label': name, 'aria-pressed': String(i === size[tool]),
        style: `--nib: ${[4, 8, 13][i]}px`, onClick: () => setSize(i),
      })));
    if (index >= 0) options.querySelectorAll('button')[index]?.focus();
  }

  // ---------- Saving ----------

  /** The drawing for Rust: what was drawn, the areas to hide and the crop.
   * Save and Copy both send this. */
  function result() {
    const { strokes, crop } = now();
    const hide = strokes.filter((s) => s.tool === 'hide').map((s) => ({ x: s.x, y: s.y, width: s.width, height: s.height }));
    return { path, ink: strokes.length ? ink.toDataURL('image/png') : null, hide, crop };
  }

  function runSave() {
    finishText();
    if (save.disabled || live) return;
    busy(save, async () => {
      const state = now();
      try {
        const saved = await call('save_drawing', result());
        savedAt = state;
        end();
        await onSaved(saved);
      } catch (e) {
        showError(e, 'Couldn’t save the drawing');
      }
    }, 'Saving…');
  }

  function runCopy() {
    finishText();
    if (copy.disabled || live) return;
    busy(copy, async () => {
      try {
        await call('copy_drawing', result());
        toast('Image copied');
      } catch (e) {
        showError(e, 'Couldn’t copy the image');
      }
    });
  }

  // ---------- Leaving ----------

  /** Closes the tools, asking first if that loses something. */
  async function leave() {
    finishText();
    if (dirty()) {
      const ok = await confirmDialog({
        title: 'Discard your drawing?', body: 'What you drew or cropped hasn’t been saved.',
        confirm: 'Discard', icon: 'pen', danger: true,
      });
      if (!ok) return false;
    }
    end();
    return true;
  }

  function end() {
    if (ended) return;
    ended = true;
    const typing = editing?.el;
    editing = null;
    typing?.remove();
    resize.disconnect();
    for (const [type, f] of [['pointerdown', onDown], ['pointermove', onMove], ['pointerup', onUp], ['pointercancel', onUp]]) stage.removeEventListener(type, f);
    delete stage.dataset.tool;
    returnImg();
    toolsHost.replaceChildren();
    onEnd();
  }

  function key(e) {
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    const byKey = !ctrl && !e.altKey && TOOLS.find((t) => t.key === k);
    if (e.key === 'Escape') leave();
    else if (ctrl && k === 'z') travel(e.shiftKey ? 1 : -1);
    else if (ctrl && k === 'y') travel(1);
    else if (ctrl && k === 's') runSave();
    else if (ctrl && k === 'c') runCopy();
    else if (byKey) choose(byKey.id);
    else return;
    e.preventDefault();
  }

  choose('pen');
  refresh();
  toolButtons[0].focus();
  return { key, leave, end };
}
