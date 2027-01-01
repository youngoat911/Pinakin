'use client';

// "Share Pinakin" on the home page: the system's share sheet where there is
// one, copying the link, and a link to each site's own share form.
import { useEffect, useState, type ComponentType, type SVGProps } from 'react';
import { toast } from '@/components/events';
import { IconLink, IconShare } from '@/components/icons';
import { IconBluesky, IconEmail, IconHackerNews, IconReddit, IconTelegram, IconWhatsApp, IconX } from '@/components/social-icons';
import { SITE_URL } from '@/lib/site';

/** The canonical address, so a copy made on a local preview gives the real one. */
const LINK = `${SITE_URL}/`;
const TEXT = 'Pinakin: screenshots and screen recording for Linux on Wayland, that AI agents can use over MCP';
/** Hacker News cuts titles at 80 characters, so it gets a shorter one. */
const HN_TITLE = 'Pinakin: screenshots and screen recording for Wayland that AI agents can use';

const u = encodeURIComponent(LINK);
const t = encodeURIComponent(TEXT);

const SITES: { label: string; href: string; Icon: ComponentType<SVGProps<SVGSVGElement>> }[] = [
  { label: 'Share on X', href: `https://x.com/intent/post?text=${t}&url=${u}`, Icon: IconX },
  { label: 'Share on Bluesky', href: `https://bsky.app/intent/compose?text=${t}%20${u}`, Icon: IconBluesky },
  { label: 'Share on Reddit', href: `https://www.reddit.com/submit?url=${u}&title=${t}`, Icon: IconReddit },
  {
    label: 'Share on Hacker News',
    href: `https://news.ycombinator.com/submitlink?u=${u}&t=${encodeURIComponent(HN_TITLE)}`,
    Icon: IconHackerNews,
  },
  { label: 'Share on WhatsApp', href: `https://wa.me/?text=${t}%20${u}`, Icon: IconWhatsApp },
  { label: 'Share on Telegram', href: `https://t.me/share/url?url=${u}&text=${t}`, Icon: IconTelegram },
];

const MAIL = `mailto:?subject=${encodeURIComponent('Pinakin')}&body=${t}%0A%0A${u}`;

async function copyLink() {
  try {
    await navigator.clipboard.writeText(LINK);
    toast('Link copied');
  } catch {
    // No clipboard (a page served over plain http) or no permission.
    toast(`Copy failed: the link is ${LINK}`);
  }
}

export default function Share() {
  // The server can't know whether the browser has a share sheet, so the
  // button appears once the page runs.
  const [canShare, setCanShare] = useState(false);
  useEffect(() => {
    setCanShare(typeof navigator.share === 'function');
  }, []);

  async function share() {
    try {
      await navigator.share({ title: 'Pinakin', text: TEXT, url: LINK });
    } catch (error) {
      // AbortError: the reader closed the sheet. Anything else: copy instead.
      if (!(error instanceof DOMException && error.name === 'AbortError')) await copyLink();
    }
  }

  return (
    <div className="share">
      <div className="share-text">
        <h2 id="share-title">Share Pinakin</h2>
        <p>Know someone who takes screenshots for an AI agent? Send them the link.</p>
      </div>
      <div className="share-actions">
        {canShare && (
          <button type="button" className="btn btn-primary" onClick={share}>
            <IconShare />
            Share…
          </button>
        )}
        <button type="button" className="btn btn-secondary" onClick={copyLink}>
          <IconLink />
          Copy link
        </button>
        <ul className="share-sites">
          {SITES.map(({ label, href, Icon }) => (
            <li key={label}>
              <a className="share-site" href={href} target="_blank" rel="noopener noreferrer" aria-label={label} title={label}>
                <Icon />
              </a>
            </li>
          ))}
          <li>
            <a className="share-site" href={MAIL} aria-label="Share by email" title="Share by email">
              <IconEmail />
            </a>
          </li>
        </ul>
      </div>
    </div>
  );
}
