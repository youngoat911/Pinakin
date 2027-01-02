// A scrollable Library catalog. Only the rows near the viewport are DOM
// elements. Paths are text, and only checked thumbnail URLs reach <img>.

import { call, errorText, fileSrc } from '../api.js';
import { icon } from '../icons.js';
import { libraryFolders } from '../library-folders.js';
import { state, subscribe } from '../store.js';
import { button, fill, formatBytes, h, pageHead, select } from '../ui.js';
import { firstRow, libraryRows, nextFile } from './library-layout.js';

const MONTH = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'long' });
const OVERSCAN = 250;
const THUMB_JOBS = 4;

export function mount(root) {
  const folders = libraryFolders();
  const manager = h('details', {}, h('summary', { text: 'Manage folders' }), folders.el);
  const status = h('p', { class: 'lead', role: 'status' });
  const warnings = h('details', { hidden: true }, h('summary', { text: 'Some folders or files could not be read' }));
  const problems = h('ul');
  warnings.append(problems);
  const search = h('input', {
    class: 'field', type: 'search', placeholder: 'Search by file name', 'aria-label': 'Search by file name',
    onInput: () => updateView(),
  });
  let kind = 'all';
  let ordering = 'date';
  root.append(pageHead('Library', 'Photos and videos from the folders you choose.',
    button({ icon: 'refresh', label: 'Rescan', onClick: () => scan() })),
    manager,
    h('div', { class: 'library-filters' },
      search,
      select({ label: 'File type', value: kind, options: [
        { value: 'all', label: 'All types' }, { value: 'photo', label: 'Photos' }, { value: 'video', label: 'Videos' },
      ], onChange: (value) => { kind = value; updateView(); } }),
      select({ label: 'Group by', value: ordering, options: [
        { value: 'date', label: 'By month' }, { value: 'folder', label: 'By folder' },
      ], onChange: (value) => { ordering = value; updateView(); } })),
    status, warnings);

  const scroll = document.getElementById('main');
  const grid = h('div', { class: 'library-grid', role: 'list', 'aria-label': 'Library files' });
  root.append(grid);

  let catalog = [];
  let files = [];
  let layout = libraryRows([], 1, 1, 1, () => '');
  let current = 0;
  let rendered = new Map();
  let sequence = 0;
  let requestedFolders;
  let frame = 0;
  let pending = 0;
  let loading = false;
  let mounted = true;

  function clearRows() {
    rendered.clear();
    grid.replaceChildren();
  }

  function updateView() {
    const query = search.value.trim().toLocaleLowerCase();
    if (grid.contains(document.activeElement)) search.focus();
    files = catalog.filter((file) => (kind === 'all' || file.kind === kind) && file.folded.includes(query));
    if (ordering === 'folder') files.sort((a, b) => a.folder === b.folder ? b.modified - a.modified : a.folder < b.folder ? -1 : 1);
    current = 0;
    if (scroll.scrollTop > 0) scroll.scrollTop = 0;
    relayout();
    if (!loading) {
      status.textContent = files.length
        ? `${files.length.toLocaleString()} ${files.length === 1 ? 'file' : 'files'}`
        : catalog.length ? 'No files match these filters.'
          : state.settings?.library_folders?.length ? 'No photos or videos were found in these folders.'
            : 'No Library folders are selected. Add one to get started.';
    }
  }

  async function scan() {
    const id = ++sequence;
    loading = true;
    catalog = [];
    updateView();
    status.textContent = 'Scanning Library folders…';
    warnings.hidden = true;
    try {
      const info = await call('library_scan');
      const next = [];
      for (let offset = 0; offset < info.count; offset += info.page_size) {
        if (id !== sequence || !mounted) return;
        const page = await call('library_page', { generation: info.generation, offset });
        for (const file of page) {
          next.push({
            ...file, folded: file.name.toLocaleLowerCase(),
            month: MONTH.format(new Date(file.modified)),
          });
        }
      }
      if (id !== sequence || !mounted) return;
      catalog = next;
      fill(problems, info.unreadable.map((problem) => h('li', { text: problem })));
      warnings.hidden = info.unreadable.length === 0;
      loading = false;
      updateView();
    } catch (error) {
      if (id !== sequence || !mounted) return;
      loading = false;
      status.textContent = `Could not scan the Library. ${errorText(error)}`;
    }
  }

  function relayout() {
    const hadFocus = grid.contains(document.activeElement);
    const width = grid.clientWidth;
    const columns = Math.max(1, Math.floor((width + 16) / 196));
    const thumb = Math.min(190, Math.floor((width - (columns - 1) * 16) / columns * 9 / 16));
    grid.style.setProperty('--library-columns', columns);
    grid.style.setProperty('--library-thumb', `${Math.max(0, thumb)}px`);
    layout = libraryRows(files, columns, thumb + 66, 38,
      (file) => ordering === 'folder' ? file.folder : file.month);
    clearRows();
    grid.style.height = `${layout.height}px`;
    if (hadFocus && files[current]) ensureVisible(current);
    renderRows();
    if (hadFocus) focusTile(current);
  }

  function makeRow(row, index) {
    const el = row.label
      ? h('h2', { class: 'library-heading truncate', text: row.label, title: row.label })
      : h('div', { class: 'tiles library-row', role: 'presentation' },
        files.slice(row.start, row.start + row.count).map((file, offset) => {
          const i = row.start + offset;
          const thumb = h('div', { class: 'thumb' }, icon(file.kind === 'video' ? 'play' : 'gallery'));
          const tile = h('div', {
            class: 'tile', role: 'listitem', tabindex: i === current ? '0' : '-1',
            'aria-posinset': i + 1, 'aria-setsize': files.length, dataset: { index: i },
            onClick: () => { current = i; focusTile(i); },
          }, thumb, h('div', { class: 'info' },
            h('div', { class: 'strong truncate', text: file.name, title: file.name }),
            h('span', { class: 'caption truncate', text: `${file.kind === 'video' ? 'Video' : 'Photo'} · ${formatBytes(file.size)}` })));
          tile.thumbnail = { file, thumb, started: false };
          return tile;
        }));
    el.style.top = `${row.top}px`;
    el.dataset.row = index;
    return el;
  }

  function viewport() {
    const top = scroll.getBoundingClientRect().top - grid.getBoundingClientRect().top;
    return [top, top + scroll.clientHeight];
  }

  function renderRows() {
    if (!mounted) return;
    const [top, bottom] = viewport();
    const visible = new Set();
    for (let i = firstRow(layout.rows, top - OVERSCAN); i < layout.rows.length && layout.rows[i].top < bottom + OVERSCAN; i++) {
      visible.add(i);
    }
    // Keep the tab stop and the user's focus even when they scroll away
    // with the mouse. This retains at most one extra row.
    if (files[current]) visible.add(layout.positions[current]);
    for (const [i, el] of rendered) {
      if (!visible.has(i)) {
        el.remove();
        rendered.delete(i);
      }
    }
    const order = [...visible].sort((a, b) => a - b);
    for (const i of order) {
      if (rendered.has(i)) continue;
      const el = makeRow(layout.rows[i], i);
      const next = order.find((j) => j > i && rendered.has(j));
      grid.insertBefore(el, rendered.get(next) ?? null);
      rendered.set(i, el);
    }
    loadVisibleThumbnails();
  }

  function loadVisibleThumbnails() {
    if (!mounted || pending >= THUMB_JOBS) return;
    const [top, bottom] = viewport();
    for (const [i, el] of rendered) {
      const row = layout.rows[i];
      if (row.top + row.height <= top || row.top >= bottom || !row.count) continue;
      for (const tile of el.children) {
        if (pending >= THUMB_JOBS) return;
        const job = tile.thumbnail;
        if (job.started) continue;
        job.started = true;
        pending++;
        call('library_thumbnail', { path: job.file.path })
          .then((path) => {
            if (!tile.isConnected) return;
            const image = h('img', { alt: '', decoding: 'async' });
            image.addEventListener('load', () => {
              if (tile.isConnected) fill(job.thumb, image);
            }, { once: true });
            image.src = fileSrc(path);
          })
          .catch(() => { /* A missing or unreadable thumbnail keeps its icon. */ })
          .finally(() => { pending--; loadVisibleThumbnails(); });
      }
    }
  }

  function ensureVisible(index) {
    const row = layout.rows[layout.positions[index]];
    const [top, bottom] = viewport();
    if (row.top < top) scroll.scrollTop += row.top - top;
    else if (row.top + row.height > bottom) scroll.scrollTop += row.top + row.height - bottom;
  }

  function focusTile(index) {
    const target = rendered.get(layout.positions[index])?.querySelector(`[data-index="${index}"]`);
    if (!target) return;
    for (const previous of grid.querySelectorAll('[tabindex="0"]')) previous.tabIndex = -1;
    target.tabIndex = 0;
    target.focus({ preventScroll: true });
  }

  grid.addEventListener('keydown', (event) => {
    if (!event.target.matches('[data-index]')) return;
    const next = nextFile(layout, current, event.key);
    if (next === null) return;
    event.preventDefault();
    current = next;
    ensureVisible(current);
    renderRows();
    focusTile(current);
  });
  const onScroll = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => { frame = 0; renderRows(); });
  };
  scroll.addEventListener('scroll', onScroll, { passive: true });
  let lastWidth;
  const size = new ResizeObserver(() => {
    if (lastWidth === grid.clientWidth) return;
    lastWidth = grid.clientWidth;
    relayout();
  });
  size.observe(grid);
  const stop = subscribe('settings', (settings) => {
    const next = JSON.stringify(settings?.library_folders ?? []);
    if (next !== requestedFolders) {
      requestedFolders = next;
      scan();
    }
  });
  requestedFolders = JSON.stringify(state.settings?.library_folders ?? []);
  scan();
  return () => {
    mounted = false;
    cancelAnimationFrame(frame);
    size.disconnect();
    scroll.removeEventListener('scroll', onScroll);
    folders.stop();
    stop();
  };
}
