'use client';

// The home page's download picker: a distro, its install command with a
// copy button, and what to do next. The static page shows Fedora 45; once
// the page runs, a link like /#arch or the reader's last choice picks
// another, and each choice goes into the address so it can be shared.
import Link from 'next/link';
import { useEffect, useMemo, useRef, useState } from 'react';
import { IconChevronDown, IconCopy, IconDownload } from '@/components/icons';
import { DEFAULT_DISTRO, FAMILIES, FAMILY_ALIASES, distros, resolveDistro } from '@/lib/distros';

const STORAGE_KEY = 'pk-distro';

function savedDistro(): string | null {
  try {
    return resolveDistro(localStorage.getItem(STORAGE_KEY) ?? '');
  } catch {
    return null; // Storage turned off.
  }
}

export default function DistroPicker({ version }: { version: string }) {
  const all = useMemo(() => distros(version), [version]);
  const [id, setId] = useState(DEFAULT_DISTRO);
  const rootRef = useRef<HTMLDivElement>(null);

  const distro = all.find((d) => d.id === id) ?? all[0];
  const releases = all.filter((d) => d.family === distro.family);

  useEffect(() => {
    const fromHash = () => resolveDistro(window.location.hash.slice(1));
    // A link to a distro scrolls to the picker, as the page has no element
    // with that id for the browser to scroll to.
    const reveal = () => {
      requestAnimationFrame(() => {
        const target = rootRef.current?.closest('section') ?? rootRef.current;
        target?.scrollIntoView({ block: 'start' });
      });
    };

    const linked = fromHash();
    if (linked) {
      setId(linked);
      reveal();
    } else {
      const saved = savedDistro();
      if (saved) setId(saved);
    }

    const onHashChange = () => {
      const next = fromHash();
      if (next) {
        setId(next);
        reveal();
      }
    };
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, []);

  function pick(next: string) {
    setId(next);
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // Storage turned off: the choice lasts until the page closes.
    }
    // replaceState, not a new history entry, and it fires no hashchange.
    window.history.replaceState(null, '', `#${next}`);
  }

  return (
    <div className="dp" ref={rootRef}>
      <div className="dp-body">
        {/* Native radios: Tab reaches the group, the arrow keys move in it. */}
        <div className="dp-families" role="radiogroup" aria-label="Your distro">
          {FAMILIES.map((family) => (
            <label key={family.id} className="dp-seg">
              <input
                type="radio"
                name="pk-distro-family"
                value={family.id}
                checked={family.id === distro.family}
                onChange={() => pick(FAMILY_ALIASES[family.id])}
              />
              <span>{family.name}</span>
            </label>
          ))}
        </div>

        <div className="dp-target">
          <p className="dp-name">
            <strong>{distro.name}</strong>
            <span className="pill">x86_64</span>
          </p>
          {releases.length > 1 && (
            <div className="dp-releases" role="radiogroup" aria-label={`${distro.familyName} release`}>
              {releases.map((release) => (
                <label key={release.id} className="dp-chip">
                  <input
                    type="radio"
                    name="pk-distro-release"
                    value={release.id}
                    checked={release.id === distro.id}
                    onChange={() => pick(release.id)}
                  />
                  <span>{release.version}</span>
                </label>
              ))}
            </div>
          )}
        </div>

        <div className="code-block">
          <div className="code-head">
            <span className="code-lang">Shell</span>
            {/* data-copy="" (not a bare data-copy, which React writes as "true"): copy the command below. */}
            <button type="button" className="copy-btn" data-copy="" aria-label="Copy to clipboard">
              <IconCopy />
              <span className="copy-label">Copy</span>
            </button>
          </div>
          <pre>
            <code>{distro.command}</code>
          </pre>
        </div>

        <div className="dp-foot">
          <a className="btn btn-secondary btn-sm" href={distro.fileUrl}>
            <IconDownload />
            Download the {distro.fileKind}
          </a>
          {distro.note && <p className="dp-note">{distro.note}</p>}
        </div>

        <details className="dp-remove">
          <summary>
            To remove it
            <IconChevronDown className="dp-remove-chevron" />
          </summary>
          <div className="dp-remove-body">
            <code>{distro.remove}</code>
            <button type="button" className="copy-btn" data-copy={distro.remove} aria-label="Copy the command that removes it">
              <IconCopy />
              <span className="copy-label">Copy</span>
            </button>
            <span>Your captures and settings stay.</span>
          </div>
        </details>
      </div>

      <div className="dp-next">
        <p>Then install your compositor's portal backend and open Pinakin from your app menu:</p>
        <dl className="dp-portals">
          <div>
            <dt>niri, GNOME</dt>
            <dd>
              <code>xdg-desktop-portal-gnome</code>
            </dd>
          </div>
          <div>
            <dt>Hyprland</dt>
            <dd>
              <code>xdg-desktop-portal-hyprland</code>
            </dd>
          </div>
          <div>
            <dt>COSMIC</dt>
            <dd>
              <code>xdg-desktop-portal-cosmic</code>
            </dd>
          </div>
        </dl>
        <ul className="dp-links">
          <li>
            Every step, checking a download, building from source: <Link href="/docs/install/">Installing Pinakin</Link>
          </li>
          <li>
            Keyboard shortcuts: <Link href="/docs/usage/#compositor-setup">Compositor setup</Link>
          </li>
          <li>
            On a Mac, the command line builds but can't capture yet:{' '}
            <Link href="/docs/install/#macos-preview">macOS (preview)</Link>
          </li>
        </ul>
      </div>
    </div>
  );
}
