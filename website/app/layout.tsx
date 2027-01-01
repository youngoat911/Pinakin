// The frame of every page: fonts, the theme, the sidebar and top bar, the
// footer, and the parts mounted once (search, Copy buttons, messages).
import './tokens.css';
import './globals.css';
import type { Metadata, Viewport } from 'next';
import localFont from 'next/font/local';
import type { ReactNode } from 'react';
import CopyHandler from '@/components/CopyHandler';
import HashLinks from '@/components/shell-hash-links';
import Footer from '@/components/Footer';
import SearchDialog from '@/components/SearchDialog';
import ShellFrame from '@/components/shell-frame';
import Toaster from '@/components/Toaster';
import { getAllOutlines } from '@/lib/docs';
import { SITE_URL, TAGLINE, withBase } from '@/lib/site';
import { VERSION } from '@/lib/version';

// The fonts are served from the site itself, cut down to Latin (fonts/).
const inter = localFont({
  src: '../fonts/Inter.woff2',
  weight: '400 600',
  variable: '--font-inter',
  display: 'swap',
});
const spaceGrotesk = localFont({
  src: '../fonts/SpaceGrotesk.woff2',
  weight: '500 700',
  variable: '--font-space-grotesk',
  display: 'swap',
});
const jetbrainsMono = localFont({
  src: '../fonts/JetBrainsMono.woff2',
  weight: '400 500',
  variable: '--font-jetbrains-mono',
  display: 'swap',
});

// Puts back the theme the reader picked (ThemeToggle saves it under
// 'pk-theme') before the first paint, so the page doesn't flash the
// system's theme first. With no choice saved, tokens.css follows the system.
const THEME_SCRIPT = `try{var t=localStorage.getItem('pk-theme');if(t==='light'||t==='dark')document.documentElement.dataset.theme=t}catch(e){}`;

const CARD_ALT =
  'The Pinakin logo, a bow and arrow, with the words MCP for AI agents, Linux and Wayland, MIT or Apache-2.0.';

export const metadata: Metadata = {
  metadataBase: new URL(`${SITE_URL}/`),
  title: {
    default: 'Pinakin: screenshots and screen recording for Wayland',
    template: '%s · Pinakin',
  },
  description: `${TAGLINE}.`,
  icons: { icon: withBase('/icon.svg') },
  openGraph: {
    siteName: 'Pinakin',
    type: 'website',
    url: `${SITE_URL}/`,
    images: [{ url: `${SITE_URL}/img/card.jpg`, width: 1200, height: 630, alt: CARD_ALT }],
  },
  twitter: { card: 'summary_large_image' },
};

export const viewport: Viewport = {
  themeColor: [
    { media: '(prefers-color-scheme: light)', color: '#ffffff' },
    { media: '(prefers-color-scheme: dark)', color: '#0e1013' },
  ],
};

export default function RootLayout({ children }: Readonly<{ children: ReactNode }>) {
  return (
    // suppressHydrationWarning: the theme script may set data-theme before React starts.
    // data-scroll-behavior: Next turns the smooth scrolling off while it changes page.
    <html
      lang="en"
      className={`${inter.variable} ${spaceGrotesk.variable} ${jetbrainsMono.variable}`}
      data-scroll-behavior="smooth"
      suppressHydrationWarning
    >
      <head>
        <script dangerouslySetInnerHTML={{ __html: THEME_SCRIPT }} />
      </head>
      <body>
        <a className="skip-link" href="#content">
          Skip to content
        </a>
        <ShellFrame version={VERSION} outlines={getAllOutlines()}>
          <main id="content" className="content" tabIndex={-1}>
            {children}
          </main>
          <Footer />
        </ShellFrame>
        <SearchDialog />
        <CopyHandler />
        <HashLinks />
        <Toaster />
      </body>
    </html>
  );
}
