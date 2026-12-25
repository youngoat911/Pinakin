// The banner above every page: the daemon is stopped, private mode is on,
// or something is being captured. Hidden when nothing needs attention.

import { setPrivate, startDaemon, stopRecording } from './actions.js';
import { recordingElapsed, state, subscribe } from './store.js';
import { busy, button, fill, formatDuration, h, keepFocus } from './ui.js';

/** ` for claude-code` when an agent asked; nothing when you did. */
const forWhom = (client) => (client?.kind === 'agent' ? ` for ${client.name}` : '');

let bannerKey = null;
const live = { timer: null, title: null, caption: null };

function bannerState() {
  const s = state.status;
  const rec = s.recordings[0];
  if (!s.running) return { key: 'stopped' };
  if (s.private_mode) return { key: 'private' };
  if (rec) return { key: `rec:${rec.id}`, rec, act: s.active.find((a) => a.kind === 'recording') };
  const shot = s.active.find((a) => a.kind === 'screenshot');
  if (shot) return { key: 'shot', act: shot };
  return { key: 'idle' };
}

function recordingText(b) {
  return `Recording ${b.act ? b.act.target : 'a display'}${forWhom(b.act?.client)}`;
}

function recordingCaption(b) {
  const startedAt = new Date(Date.now() - recordingElapsed() * 1000)
    .toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false });
  const s = state.settings;
  const folder = s && String(b.rec.path).startsWith(s.video_dir_path) ? s.video_dir : String(b.rec.path).replace(/\/[^/]*$/, '');
  return `Started ${startedAt} · ${b.rec.fps} fps · saving to ${folder}`;
}

/** Shows the banner, or hides it when nothing needs attention. */
function render(host) {
  const b = bannerState();
  if (b.key === bannerKey) {
    if (live.timer) live.timer.textContent = formatDuration(recordingElapsed());
    if (b.rec && live.title) live.title.textContent = recordingText(b);
    if (b.act && b.key === 'shot' && live.title) live.title.textContent = `Taking a screenshot of ${b.act.target}${forWhom(b.act.client)}`;
    return;
  }
  bannerKey = b.key;
  live.timer = null;
  live.title = h('div', { class: 'strong' });
  live.caption = h('div', { class: 'caption' });
  let tone = '';
  let dot = '';
  let action = null;
  if (b.key === 'stopped') {
    live.title.textContent = 'The Pinakin daemon isn’t running';
    live.caption.textContent = 'It starts by itself when you or an agent capture.';
    tone = 'warning';
    dot = 'warning';
    action = button({ kind: 'secondary', icon: 'power', label: 'Start daemon', dataset: { key: 'banner-action' }, onClick: (e) => busy(e.currentTarget, startDaemon) });
  } else if (b.key === 'private') {
    live.title.textContent = 'Private mode is on';
    live.caption.textContent = 'Keybinds, the CLI and agents can’t capture until you turn it off.';
    tone = 'private';
    dot = 'private';
    action = button({ kind: 'secondary', label: 'Turn off', dataset: { key: 'banner-action' }, onClick: (e) => busy(e.currentTarget, () => setPrivate(false).catch(() => {})) });
  } else if (b.rec) {
    live.title.textContent = recordingText(b);
    live.caption.textContent = recordingCaption(b);
    live.timer = h('span', { class: 'timer', 'aria-hidden': 'true', text: formatDuration(recordingElapsed()) });
    tone = 'rec';
    dot = 'rec';
    action = button({ kind: 'secondary', icon: 'stop', label: 'Stop', dataset: { key: 'banner-action' }, onClick: (e) => busy(e.currentTarget, () => stopRecording(b.rec.id), 'Saving…') });
  } else if (b.key === 'shot') {
    live.title.textContent = `Taking a screenshot of ${b.act.target}${forWhom(b.act.client)}`;
    live.caption.textContent = 'Answer the dialog if one is open.';
    dot = 'success';
  }
  host.hidden = b.key === 'idle';
  keepFocus(host, () => fill(host, b.key === 'idle' ? null : h('div', { class: `banner ${tone}`, role: 'status' },
    h('span', { class: `dot big ${dot}` }),
    h('div', { class: 'stack' }, live.title, live.caption),
    live.timer, action)));
}

export function mountBanner(host) {
  let known = false; // Until the first status, "stopped" would be a guess.
  const update = () => { if (known) render(host); };
  subscribe('status', () => { known = true; update(); });
  subscribe('settings', update);
  subscribe('tick', update);
}
