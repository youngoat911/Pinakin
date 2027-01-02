// Shows a Library picture in an <img>: the file itself where the web view can,
// and a converted copy where it can't, such as HEIC and TIFF (D141).

import { call } from './api.js';

const url = (path) => window.__TAURI__.core.convertFileSrc(path, 'library');

function loads(img, src) {
  return new Promise((resolve) => {
    img.onload = () => resolve(true);
    img.onerror = () => resolve(false);
    img.src = src;
  });
}

/** Rejects with `{ code, message }` when the picture can't be shown. */
export async function showLibraryImage(img, path) {
  if (await loads(img, url(path))) return;
  await call('library_image_prepare', { path });
  if (!await loads(img, `${url(path)}?decoded`)) {
    throw { code: 'image_unreadable', message: 'This image could not be shown' };
  }
}
