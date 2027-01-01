// Shapes shared by the server code that reads the docs and the components
// that show them.

/** A section heading on a docs page, for the sidebar and "On this page". */
export type Heading = {
  depth: 2 | 3;
  /** The id of the heading element, the part after # in links. */
  id: string;
  /** The heading as plain text. */
  text: string;
};

/** One section of the site in the search index (/search.json). */
export type SearchEntry = {
  /** The short title of the page the section is on, e.g. "Install". */
  page: string;
  /** The section's heading as plain text. */
  title: string;
  /** Where it is, without the base path: "/docs/usage/#niri", or "/#download". */
  href: string;
  /** The section's text as plain text, for matching and the snippet. */
  text: string;
};
