'use client';

// What every Copy button on the site does. The buttons are plain markup in
// the docs' HTML and on the home page (see the contract's "Copy buttons"):
// one listener here handles all of them, including ones added later.
import { useEffect } from 'react';
import { toast } from './events';

/** How long a button says "Copied". */
const COPIED_MS = 1600;

/** A button showing "Copied": its timer, and what to put back after. */
type Copied = { timer: number; name: string | null; label: string | null };

function showCopied(button: HTMLElement, copied: WeakMap<HTMLElement, Copied>) {
  const labelEl = button.querySelector('.copy-label');
  // A second click while it says "Copied" keeps the first click's originals.
  const before = copied.get(button) ?? {
    timer: 0,
    name: button.getAttribute('aria-label'),
    label: labelEl?.textContent ?? null,
  };
  window.clearTimeout(before.timer);

  button.dataset.copied = 'true';
  if (labelEl) labelEl.textContent = 'Copied';
  // The visible label isn't the button's name, so tell screen readers too.
  if (before.name) button.setAttribute('aria-label', 'Copied');

  const timer = window.setTimeout(() => {
    copied.delete(button);
    delete button.dataset.copied;
    if (labelEl && before.label !== null) labelEl.textContent = before.label;
    if (before.name) button.setAttribute('aria-label', before.name);
  }, COPIED_MS);
  copied.set(button, { ...before, timer });
}

/** Where the clipboard is out of reach (an http page, a refused permission),
 *  selects the code so Ctrl+C copies it. */
function selectForCopy(pre: Element | null) {
  if (pre) {
    const range = document.createRange();
    range.selectNodeContents(pre);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  }
  toast('Press Ctrl+C to copy');
}

export default function CopyHandler() {
  useEffect(() => {
    const copied = new WeakMap<HTMLElement, Copied>();

    const onClick = async (event: MouseEvent) => {
      if (!(event.target instanceof Element)) return;
      const button = event.target.closest<HTMLElement>('[data-copy]');
      if (!button) return;

      // data-copy="text" copies that text; a bare data-copy copies the
      // block's code, without the line break at its end.
      const pre = button.closest('.code-block')?.querySelector('pre') ?? null;
      const text = button.dataset.copy || (pre?.textContent ?? '').replace(/\s+$/, '');
      if (!text) return;

      try {
        await navigator.clipboard.writeText(text);
        showCopied(button, copied);
      } catch {
        selectForCopy(pre);
      }
    };

    document.addEventListener('click', onClick);
    return () => document.removeEventListener('click', onClick);
  }, []);

  return null;
}
