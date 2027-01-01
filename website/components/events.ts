// Messages any client component can send to the two parts of the layout
// that are mounted once: <Toaster/> and <SearchDialog/>. They are window
// events, so a caller needs no context or props, only these functions.

export const TOAST_EVENT = 'pk:toast';
export const SEARCH_EVENT = 'pk:search';

export type ToastDetail = { message: string };

declare global {
  interface WindowEventMap {
    'pk:toast': CustomEvent<ToastDetail>;
    'pk:search': CustomEvent<null>;
  }
}

/** Shows a short message at the bottom of the screen, and reads it out. */
export function toast(message: string): void {
  window.dispatchEvent(new CustomEvent<ToastDetail>(TOAST_EVENT, { detail: { message } }));
}

/** Opens the search dialog. */
export function openSearch(): void {
  window.dispatchEvent(new CustomEvent<null>(SEARCH_EVENT, { detail: null }));
}

/**
 * Scrolls to the element a "#id" names on this page, and puts the #id in
 * the address, as following a link to it does. Next.js's router doesn't
 * scroll when the address already ends in that #id, so a second click on
 * the same link did nothing. Returns false when the page has no such
 * element.
 */
export function scrollToHash(hash: string): boolean {
  const id = decodeHash(hash);
  const target = id ? document.getElementById(id) : null;
  if (!target) return false;
  if (decodeHash(location.hash) !== id) history.pushState(null, '', `#${encodeURIComponent(id)}`);
  // On the next frame, once the click has closed the drawer or the list
  // above the target. html's scroll-behavior makes it smooth, unless the
  // reader asked for less motion.
  requestAnimationFrame(() => target.scrollIntoView({ block: 'start' }));
  return true;
}

/** The id in a "#id", decoded; as it is if it isn't valid encoding. */
function decodeHash(hash: string): string {
  const id = hash.replace(/^#/, '');
  try {
    return decodeURIComponent(id);
  } catch {
    return id;
  }
}
