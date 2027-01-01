// The distros in the home page's picker: each release's package, the
// command that installs it and the one that removes it. Client-safe: it
// reads no files, so the picker gets the version as a prop.
// When the list of distros changes, docs/releasing.md lists the other places.
import { REPO_URL } from '@/lib/site';

export type FamilyId = 'fedora' | 'opensuse' | 'arch' | 'debian' | 'ubuntu';

export type Distro = {
  /** Also the URL hash that opens the picker on it: /#fedora-44. */
  id: string;
  family: FamilyId;
  /** The family's name on its button: "openSUSE". */
  familyName: string;
  /** The full name: "Ubuntu 24.04, Pop!_OS 24.04". */
  name: string;
  /** The release within the family, on its button: "Leap 16.0". None for Arch. */
  version?: string;
  command: string;
  fileName: string;
  fileUrl: string;
  fileKind: '.rpm' | '.deb' | 'package';
  remove: string;
  note?: string;
};

export const FAMILIES: { id: FamilyId; name: string }[] = [
  { id: 'fedora', name: 'Fedora' },
  { id: 'opensuse', name: 'openSUSE' },
  { id: 'arch', name: 'Arch' },
  { id: 'debian', name: 'Debian' },
  { id: 'ubuntu', name: 'Ubuntu' },
];

export const DEFAULT_DISTRO = 'fedora-45';

/** The release a family's name picks, in the hash (/#ubuntu) and on its button. */
export const FAMILY_ALIASES: Record<FamilyId, string> = {
  fedora: 'fedora-45',
  opensuse: 'opensuse-tumbleweed',
  arch: 'arch',
  debian: 'debian-13',
  ubuntu: 'ubuntu-24-04',
};

/** How each family installs a package file given by its link. */
const TOOLS: Record<FamilyId, {
  fileKind: Distro['fileKind'];
  install: (url: string, file: string) => string;
  remove: string;
  note?: string;
}> = {
  fedora: {
    fileKind: '.rpm',
    install: (url) => `sudo dnf install ${url}`,
    remove: 'sudo dnf remove pinakin',
  },
  opensuse: {
    fileKind: '.rpm',
    install: (url) => `sudo zypper install --allow-unsigned-rpm ${url}`,
    remove: 'sudo zypper remove pinakin',
    note: "The packages aren't signed yet, hence --allow-unsigned-rpm.",
  },
  // pacman needs the file: given a link, it also looks for a signature.
  arch: {
    fileKind: 'package',
    install: (url, file) => `curl -LO ${url} && sudo pacman -U ./${file}`,
    remove: 'sudo pacman -R pinakin',
  },
  debian: {
    fileKind: '.deb',
    install: (url, file) => `wget ${url} && sudo apt install ./${file}`,
    remove: 'sudo apt purge pinakin',
  },
  ubuntu: {
    fileKind: '.deb',
    install: (url, file) => `wget ${url} && sudo apt install ./${file}`,
    remove: 'sudo apt purge pinakin',
  },
};

/** The releases, in the picker's order, and each one's package file name. */
const RELEASES: { id: string; family: FamilyId; name: string; version?: string; file: (v: string) => string }[] = [
  { id: 'fedora-45', family: 'fedora', name: 'Fedora 45', version: '45', file: (v) => `pinakin-${v}-1.fc45.x86_64.rpm` },
  { id: 'fedora-44', family: 'fedora', name: 'Fedora 44', version: '44', file: (v) => `pinakin-${v}-1.fc44.x86_64.rpm` },
  {
    id: 'opensuse-tumbleweed',
    family: 'opensuse',
    name: 'openSUSE Tumbleweed',
    version: 'Tumbleweed',
    file: (v) => `pinakin-${v}-1.suse.tw.x86_64.rpm`,
  },
  {
    id: 'opensuse-leap',
    family: 'opensuse',
    name: 'openSUSE Leap 16.0',
    version: 'Leap 16.0',
    file: (v) => `pinakin-${v}-1.suse.lp160.x86_64.rpm`,
  },
  { id: 'arch', family: 'arch', name: 'Arch Linux, CachyOS, EndeavourOS', file: (v) => `pinakin-${v}-1-x86_64.archlinux.pkg.tar.zst` },
  // GitHub serves the .deb files with the '+' as it is in the path.
  { id: 'debian-13', family: 'debian', name: 'Debian 13', version: '13', file: (v) => `pinakin_${v}-1+deb13_amd64.deb` },
  {
    id: 'ubuntu-24-04',
    family: 'ubuntu',
    name: 'Ubuntu 24.04, Pop!_OS 24.04',
    version: '24.04',
    file: (v) => `pinakin_${v}-1+ubuntu24.04_amd64.deb`,
  },
  { id: 'ubuntu-26-04', family: 'ubuntu', name: 'Ubuntu 26.04', version: '26.04', file: (v) => `pinakin_${v}-1+ubuntu26.04_amd64.deb` },
];

/** Every release's package and commands for one version of Pinakin. */
export function distros(version: string): Distro[] {
  const base = `${REPO_URL}/releases/download/v${version}/`;
  return RELEASES.map((release) => {
    const tool = TOOLS[release.family];
    const fileName = release.file(version);
    const fileUrl = base + fileName;
    const familyName = FAMILIES.find((f) => f.id === release.family)?.name ?? release.family;
    return {
      id: release.id,
      family: release.family,
      familyName,
      name: release.name,
      version: release.version,
      command: tool.install(fileUrl, fileName),
      fileName,
      fileUrl,
      fileKind: tool.fileKind,
      remove: tool.remove,
      note: tool.note,
    };
  });
}

/** The release a URL hash or a saved choice names ("arch", "fedora-44",
 *  "ubuntu"), or null if it names none. */
export function resolveDistro(key: string): string | null {
  const name = key.toLowerCase();
  if (RELEASES.some((r) => r.id === name)) return name;
  return Object.hasOwn(FAMILY_ALIASES, name) ? FAMILY_ALIASES[name as FamilyId] : null;
}
