// The quiet row under every page.
import { GITHUB_LINKS, blobUrl, withBase } from '@/lib/site';

const LINKS = [
  { href: GITHUB_LINKS.source, label: 'Source' },
  { href: GITHUB_LINKS.releases, label: 'Releases' },
  { href: GITHUB_LINKS.newIssue, label: 'Report a bug' },
  { href: GITHUB_LINKS.security, label: 'Security' },
  { href: GITHUB_LINKS.codeOfConduct, label: 'Code of conduct' },
  { href: withBase('/fonts/OFL.txt'), label: 'Fonts: OFL' },
];

export default function Footer() {
  return (
    <footer className="site-footer">
      <p>
        Pinakin is licensed under <a href={blobUrl('LICENSE-MIT')}>MIT</a> or{' '}
        <a href={blobUrl('LICENSE-APACHE')}>Apache-2.0</a>.
      </p>
      <ul className="footer-links">
        {LINKS.map((link) => (
          <li key={link.label}>
            <a href={link.href}>{link.label}</a>
          </li>
        ))}
      </ul>
      <p>No trackers, no cookies.</p>
    </footer>
  );
}
