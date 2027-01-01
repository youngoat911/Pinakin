'use client';

// The tour on the home page: the showcase GIF in a window frame. Readers who
// asked for less motion get a still and a Play button instead, and anyone
// can pause it (a GIF can't pause, so pausing shows the still).
import { useEffect, useRef, useState, type MouseEvent } from 'react';
import { IconPause, IconPlay } from '@/components/icons';
import { withBase } from '@/lib/site';

const GIF = withBase('/media/pinakin-showcase.gif');
const POSTER = withBase('/img/poster.webp');
const ALT =
  'A 30-second tour of Pinakin: the capture bar, drawing on a screenshot, Claude Code taking a screenshot over MCP, the approval prompt and private mode.';

/** 'auto' follows the reader's motion setting until they press a button. */
type Mode = 'auto' | 'playing' | 'paused';

export default function Showcase() {
  const [mode, setMode] = useState<Mode>('auto');
  const [reduceMotion, setReduceMotion] = useState(false);
  const toggleRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const query = window.matchMedia('(prefers-reduced-motion: reduce)');
    const update = () => setReduceMotion(query.matches);
    update();
    query.addEventListener('change', update);
    return () => query.removeEventListener('change', update);
  }, []);

  const playing = mode === 'playing' || (mode === 'auto' && !reduceMotion);

  function playFromCentre(event: MouseEvent<HTMLButtonElement>) {
    // The centre button goes away once the GIF plays: keep keyboard focus
    // on the toggle, which now pauses.
    const hadFocus = document.activeElement === event.currentTarget;
    setMode('playing');
    if (hadFocus) toggleRef.current?.focus();
  }

  return (
    <figure className="tour">
      <div className="tour-frame">
        <div className="tour-bar" aria-hidden="true">
          <span className="tour-dots">
            <span />
            <span />
            <span />
          </span>
          <span className="tour-title">Pinakin</span>
        </div>
        {/* The still sits behind the image, so the frame isn't empty while the GIF loads. */}
        <div className="tour-screen" style={{ backgroundImage: `url(${POSTER})` }}>
          {mode === 'auto' ? (
            // The browser picks: the still for readers who asked for less
            // motion, so they don't download the 9 MB GIF at all.
            <picture>
              <source media="(prefers-reduced-motion: reduce)" srcSet={POSTER} />
              <img src={GIF} width={800} height={450} alt={ALT} fetchPriority="high" decoding="async" />
            </picture>
          ) : (
            // A new element each time, so playing again starts the GIF from
            // the beginning in browsers that keep one animation per element.
            <img key={mode} src={playing ? GIF : POSTER} width={800} height={450} alt={ALT} decoding="async" />
          )}
          {!playing && (
            <button type="button" className="tour-play" onClick={playFromCentre}>
              <IconPlay />
              Play the tour
            </button>
          )}
          <button
            ref={toggleRef}
            type="button"
            className="tour-toggle"
            aria-label={playing ? 'Pause the tour' : 'Play the tour'}
            title={playing ? 'Pause' : 'Play'}
            onClick={() => setMode(playing ? 'paused' : 'playing')}
          >
            {playing ? <IconPause /> : <IconPlay />}
          </button>
        </div>
      </div>
      <figcaption>
        A 30-second tour: the capture bar, drawing on a screenshot, Claude Code taking a screenshot over MCP, the approval
        prompt and private mode.
      </figcaption>
    </figure>
  );
}
