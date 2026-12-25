// Home: the capture card, private mode, and the newest captures.

import { call } from '../api.js';
import { icon } from '../icons.js';
import { selectArea, setPrivate, startRecording, stopRecording, takeScreenshot } from '../actions.js';
import { recall, remember, state, subscribe } from '../store.js';
import { tile, tileGrid } from '../tiles.js';
import {
  busy, button, chipGroup, fill, h, kbd, keepFocus, pageHead, sectionHead, select,
} from '../ui.js';

export function mount(root) {
  const stops = [];

  // ---------- Header, with private mode ----------

  const privateToggle = h('button', {
    class: 'private-toggle', type: 'button', role: 'switch', 'aria-checked': 'false',
    onClick: async () => {
      privateToggle.disabled = true;
      try {
        await setPrivate(!state.status.private_mode);
      } catch {
        // Reported by setPrivate.
      } finally {
        privateToggle.disabled = false;
      }
    },
  }, icon('eyeoff'), h('span', { text: 'Private mode' }), h('span', { class: 'track', 'aria-hidden': 'true' }));

  root.append(pageHead('Home', 'Capture your screen, and see what agents capture.', privateToggle));

  // ---------- Capture ----------

  // One card for everything (D115): what to make, then what of.
  let mode = recall('captureMode', 'shot') === 'record' ? 'record' : 'shot';
  /** `area`, `''` for every display (or the portal's choice), or a display. */
  function target() {
    const t = recall('captureTarget', 'area');
    return t === 'area' || state.displays.some((d) => d.name === t) ? t : '';
  }

  const keysHost = h('span', { class: 'keys-host' });
  const caption = h('p', { class: 'caption' });
  const targetHost = h('span', { style: 'display: contents' });
  const buttonHost = h('span', { style: 'display: contents' });

  const modes = chipGroup({
    label: 'What to capture',
    value: mode,
    options: [{ value: 'shot', label: 'Screenshot' }, { value: 'record', label: 'Record' }],
    onChange: (v) => { mode = v; remember('captureMode', v); renderCard(); },
  });
  modes.classList.add('segmented');

  const card = h('section', { class: 'capture', 'aria-label': 'Capture' },
    h('div', { class: 'top' }, modes, keysHost),
    h('div', { class: 'controls' }, targetHost, buttonHost),
    caption);
  root.append(card);

  function capture(btn) {
    const t = target();
    if (t === 'area') return busy(btn, () => selectArea(mode), 'Selecting…');
    if (mode === 'record') return busy(btn, () => startRecording({ display: t || null }), 'Starting…');
    return busy(btn, () => takeScreenshot({ display: t || null }), 'Capturing…');
  }

  // The key chip shows what the compositor really binds. On niri, which
  // Pinakin can read, an unbound action links to the setup instead.
  let binds = null;
  function renderKeys() {
    const t = target();
    let id = null;
    if (t === 'area') id = mode === 'record' ? 'select_record' : 'select';
    else if (t === '') id = mode === 'record' ? 'record' : 'screenshot';
    const b = binds?.binds.find((x) => x.id === id);
    if (!id) {
      fill(keysHost); // No key captures one display.
    } else if (!binds?.niri) {
      const keys = state.settings?.hotkeys?.[id];
      fill(keysHost, keys ? kbd(keys) : null);
    } else if (b?.bound) {
      fill(keysHost, h('kbd', { text: b.bound.replace(/^Mod\+/, 'Super+'), title: 'Bound in your niri config' }));
    } else {
      fill(keysHost, h('a', { class: 'kbd-link', href: '#settings/shortcuts', text: 'Add shortcut', title: 'Set up a key for this in niri' }));
    }
  }
  async function loadBinds() {
    try {
      binds = await call('shortcuts');
    } catch {
      binds = null;
    }
    renderKeys();
  }

  function renderCaption() {
    const s = state.settings;
    const area = target() === 'area';
    if (mode === 'record') {
      caption.textContent = `${area ? 'Drag a rectangle to record it' : 'Records one screen'} as MP4 at ${s?.fps ?? 30} fps.`;
    } else {
      const format = (s?.screenshot_format ?? 'png').toUpperCase();
      caption.textContent = area
        ? `The screen freezes. Drag a rectangle to save it as ${format} and copy it. Esc cancels.`
        : `Saved as ${format}. Pinakin hides first, so it isn’t in the picture.`;
    }
  }

  let shown = null;
  /** The main button, rebuilt only when it changes, so a busy one stays. */
  function renderButton() {
    const rec = mode === 'record' ? state.status.recordings[0] : null;
    const key = `${mode}:${rec?.id ?? ''}`;
    if (shown === key) return;
    shown = key;
    const props = { dataset: { key: 'capture' } };
    keepFocus(card, () => fill(buttonHost, rec
      ? button({ ...props, kind: 'danger', icon: 'stop', label: 'Stop', onClick: (e) => busy(e.currentTarget, () => stopRecording(rec.id), 'Saving…') })
      : button({
        ...props, kind: 'primary',
        icon: mode === 'record' ? 'record' : 'camera', label: mode === 'record' ? 'Record' : 'Capture',
        onClick: (e) => capture(e.currentTarget),
      })));
  }

  function renderTarget() {
    keepFocus(card, () => fill(targetHost, select({
      key: 'target', label: mode === 'record' ? 'What to record' : 'What to capture', value: target(),
      options: [
        { value: 'area', label: 'Select area' },
        { value: '', label: mode === 'record' ? 'Choose in the dialog' : 'All displays' },
        ...state.displays.map((d) => ({ value: d.name, label: `${d.name} · ${d.logical.width}×${d.logical.height}` })),
      ],
      onChange: (v) => { remember('captureTarget', v); renderKeys(); renderCaption(); },
    })));
  }

  function renderCard() {
    renderTarget();
    renderButton();
    renderKeys();
    renderCaption();
  }

  function renderPrivate() {
    const on = state.status.private_mode;
    privateToggle.setAttribute('aria-checked', String(on));
    card.classList.toggle('disabled', on);
    card.inert = on;
  }

  // ---------- Recent captures ----------

  const recent = tileGrid('Recent captures', () => state.captures);
  const recentEmpty = h('div', { class: 'empty', hidden: true },
    icon('gallery'), h('h2', { text: 'No captures yet' }),
    h('p', { text: 'Take a screenshot above, or use your keybind. Agents’ captures show up here too.' }));
  root.append(h('section', { class: 'section' },
    sectionHead('Recent captures', null, button({ kind: 'ghost', icon: 'gallery', label: 'Open gallery', onClick: () => { location.hash = '#gallery'; } })),
    recent, recentEmpty));

  let shownColumns = 0;
  function renderRecent() {
    const columns = getComputedStyle(recent).gridTemplateColumns.split(' ').filter(Boolean).length || 3;
    shownColumns = columns;
    const items = state.captures.slice(0, columns);
    recentEmpty.hidden = !state.capturesLoaded || items.length > 0;
    recent.hidden = items.length === 0;
    keepFocus(recent, () => fill(recent, items.map(tile)));
    recent.roving();
  }
  const resize = new ResizeObserver(() => {
    const columns = getComputedStyle(recent).gridTemplateColumns.split(' ').filter(Boolean).length;
    if (columns && columns !== shownColumns) renderRecent();
  });
  resize.observe(root);

  // ---------- Wiring ----------

  const onStatus = () => { renderButton(); renderPrivate(); };
  const onSettings = () => { renderCaption(); loadBinds(); };
  stops.push(subscribe('status', onStatus), subscribe('settings', onSettings),
    subscribe('displays', renderCard), subscribe('captures', renderRecent));
  renderCard();
  renderPrivate();
  loadBinds();
  renderRecent();

  return () => {
    resize.disconnect();
    for (const stop of stops) stop();
  };
}
