// Starts the window: theme, sidebar, pages, and the backend's events.

import { call, fileSrc, on } from './api.js';
import { savedActions } from './actions.js';
import { mountBanner } from './banner.js';
import { mountCompact } from './compact.js';
import { icon } from './icons.js';
import { isCompact, setCompact } from './layout.js';
import * as activity from './pages/activity.js';
import * as gallery from './pages/gallery.js';
import * as home from './pages/home.js';
import * as library from './pages/library.js';
import * as settings from './pages/settings.js';
import {
  emit, loadCaptures, loadSettings, recall, refreshStatus, remember, setStatus, subscribe,
} from './store.js';
import { closeMenu, h, showError, toast } from './ui.js';
import { closeViewer, isDrawing, viewCapture } from './viewer.js';

const PAGES = { home, gallery, library, activity, settings };
const ORDER = ['home', 'gallery', 'activity', 'settings', 'library'];

const main = document.getElementById('main');

// ---------- Theme ----------

/** `dark` or `light` from the desktop; anything else follows the webview. */
function applyTheme(theme) {
  const root = document.documentElement;
  if (theme === 'dark' || theme === 'light') root.dataset.theme = theme;
  else delete root.dataset.theme;
}

// ---------- Sidebar ----------

// The menu button folds the sidebar to its icons. Until it is used, narrow
// windows start folded.
const NARROW = matchMedia('(max-width: 719px)');
const menuButton = document.getElementById('menu-button');

function renderSidebar() {
  const folded = recall('sidebarFolded', null) ?? NARROW.matches;
  document.querySelector('.app').classList.toggle('folded', folded);
  menuButton.setAttribute('aria-expanded', String(!folded));
  menuButton.title = folded ? 'Expand the sidebar' : 'Collapse the sidebar';
  menuButton.setAttribute('aria-label', menuButton.title);
}
menuButton.addEventListener('click', () => {
  remember('sidebarFolded', menuButton.getAttribute('aria-expanded') === 'true');
  renderSidebar();
});
NARROW.addEventListener('change', renderSidebar);

// ---------- Pages ----------

let current = null;

function parseHash() {
  const [name, ...rest] = location.hash.replace(/^#/, '').split('/');
  return { name: PAGES[name] ? name : 'home', params: rest };
}

function route() {
  const { name, params } = parseHash();
  if (current?.name === name) {
    current.route?.(params);
    return;
  }
  closeMenu(false);
  closeViewer(true);
  current?.unmount?.();
  const root = h('div', { class: 'page', dataset: { page: name } });
  main.replaceChildren(root);
  main.scrollTop = 0;
  const mounted = PAGES[name].mount(root, params);
  current = { name, ...(typeof mounted === 'function' ? { unmount: mounted } : mounted) };
  for (const a of document.querySelectorAll('.nav a')) {
    if (a.getAttribute('href') === `#${name}`) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  }
  document.title = `${root.querySelector('h1')?.textContent ?? 'Pinakin'} · Pinakin`;
  if (started) root.querySelector('h1')?.focus({ preventScroll: true });
}

/** Shows a page in the full window, leaving the small one (D122). */
function openPage(name) {
  if (isCompact()) {
    setCompact(false);
    // Afresh: what the page shows may have changed since it was last open.
    current?.unmount?.();
    current = null;
    if (parseHash().name === name) return route();
  }
  location.hash = `#${name}`;
}

/** Goes back to the small window. */
function shrink() {
  closeMenu(false);
  closeViewer(true);
  setCompact(true);
}

let started = false;

document.addEventListener('keydown', (e) => {
  // Ctrl+1 to Ctrl+5 switch pages.
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && /^[1-5]$/.test(e.key)) {
    e.preventDefault();
    if (!isDrawing()) openPage(ORDER[Number(e.key) - 1]);
  }
});

// ---------- Start ----------

async function start() {
  renderSidebar();
  for (const el of document.querySelectorAll('[data-icon]')) el.prepend(icon(el.dataset.icon));

  applyTheme(await call('theme').catch(() => null));
  on('theme', applyTheme);
  on('status', setStatus);
  on('captures-changed', () => loadCaptures());
  on('activity-changed', () => {
    emit('activity-changed');
    // A capture's source comes from the log, which may land after the file.
    loadCaptures();
  });
  on('toast', (error) => showError(error, 'The tray action failed'));
  on('announce', ({ title, detail, path, picture }) => {
    toast(title, { detail, picture: picture ? fileSrc(picture) : null, actions: path ? savedActions(path) : [] });
    loadCaptures();
  });
  // A click on the notification of a capture.
  on('view', viewCapture);

  // Closed to the tray: it opens small next time, unless that would throw
  // a drawing away.
  on('window-closed', () => { if (!isDrawing()) shrink(); });

  subscribe('view', viewCapture);
  document.getElementById('shrink').addEventListener('click', shrink);
  mountCompact(document.getElementById('compact'), openPage);
  mountBanner(document.getElementById('banner'));
  // The recording dot blinks with the second's tick (see .dot.rec).
  let dim = false;
  subscribe('tick', () => {
    dim = !dim;
    for (const dot of document.querySelectorAll('.dot.rec')) dot.classList.toggle('dim', dim);
  });

  const [, loaded] = await Promise.allSettled([refreshStatus(), loadSettings()]);
  if (loaded.status === 'rejected') showError(loaded.reason, 'Couldn’t read the settings');

  window.addEventListener('hashchange', route);
  route();
  started = true;
  loadCaptures();
}

start().catch((e) => showError(e, 'Pinakin couldn’t start'));
