// Shared folder settings for the Library and Settings pages.

import { call } from './api.js';
import { set, state, subscribe } from './store.js';
import { button, fill, h, showError } from './ui.js';

export function libraryFolders() {
  const input = h('input', {
    class: 'field', type: 'text', placeholder: '~/Pictures', 'aria-label': 'Library folder path',
  });
  const add = button({ label: 'Add folder', type: 'submit' });
  const list = h('ul', { class: 'library-folder-list', 'aria-label': 'Chosen folders' });
  let saving = false;

  function render() {
    const folders = state.settings?.library_folders;
    input.disabled = add.disabled = saving || !folders;
    fill(list, (folders ?? []).map((path) => h('li', {},
      h('span', { class: 'selectable', text: path }),
      button({
        kind: 'ghost', label: 'Remove', 'aria-label': `Remove ${path} from the Library`, disabled: saving,
        onClick: () => save(folders.filter((folder) => folder !== path)),
      }))));
  }

  async function save(folders) {
    if (saving) return;
    saving = true;
    render();
    try {
      set('settings', await call('set_setting', { key: 'library_folders', value: folders }));
      input.value = '';
    } catch (e) {
      showError(e, 'Library folders were not saved');
    } finally {
      saving = false;
      render();
      input.focus();
    }
  }

  const form = h('form', {
    class: 'library-folder-form',
    onSubmit: (event) => {
      event.preventDefault();
      const folders = state.settings?.library_folders;
      const value = input.value.trim();
      if (folders && value && !folders.includes(value)) save([...folders, value]);
    },
  }, input, add);
  const el = h('div', { class: 'card library-folders' },
    h('p', { class: 'caption', text: 'Enter a full folder path. ~ means your home folder. Removing a folder from the Library never deletes its files.' }),
    list, form);
  render();
  return { el, stop: subscribe('settings', render) };
}
