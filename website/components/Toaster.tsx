'use client';

// The one place toast() messages show: a polite live region at the bottom
// of the screen, so screen readers read each message out too. One message
// at a time; a new one replaces the last.
import { useEffect, useState } from 'react';
import { TOAST_EVENT } from './events';

/** How long a message stays. The fade in globals.css lasts as long. */
const SHOW_MS = 2400;

export default function Toaster() {
  const [toast, setToast] = useState<{ message: string; id: number } | null>(null);

  useEffect(() => {
    let timer = 0;
    let count = 0;
    const onToast = (event: CustomEvent<{ message: string }>) => {
      count += 1;
      setToast({ message: event.detail.message, id: count });
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setToast(null), SHOW_MS);
    };
    window.addEventListener(TOAST_EVENT, onToast);
    return () => {
      window.removeEventListener(TOAST_EVENT, onToast);
      window.clearTimeout(timer);
    };
  }, []);

  return (
    <div className="toaster" role="status" aria-live="polite" aria-atomic="true">
      {/* The key starts the animation again for each message, even a repeated one. */}
      {toast && (
        <p key={toast.id} className="toast">
          {toast.message}
        </p>
      )}
    </div>
  );
}
