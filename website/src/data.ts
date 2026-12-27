export const RELEASE = {
  version: 'v1.3.0',
  filename: 'RustyPhotos-v1.3.0-windows-x64.exe',
  size: '8.35 MB',
  sha256: 'c5b9edc8eaf5cf072baf268a1898b9a614cc7cf463aa156c680befe79279a0f5',
} as const;

export const LINKS = {
  repo: 'https://github.com/ghanenxra/Rusty-Photos',
  releases: 'https://github.com/ghanenxra/Rusty-Photos/releases/latest',
  downloadExe:
    'https://github.com/ghanenxra/Rusty-Photos/releases/download/v1.3.0/RustyPhotos-v1.3.0-windows-x64.exe',
  checksums:
    'https://github.com/ghanenxra/Rusty-Photos/releases/download/v1.3.0/SHA256SUMS.txt',
  deviceNotes: 'https://github.com/ghanenxra/Rusty-Photos/blob/main/docs/DEVICE_NOTES.md',
  privacy: 'https://github.com/ghanenxra/Rusty-Photos/blob/main/docs/PRIVACY.md',
  architecture: 'https://github.com/ghanenxra/Rusty-Photos/blob/main/docs/ARCHITECTURE.md',
  codeSigning: 'https://github.com/ghanenxra/Rusty-Photos/blob/main/docs/CODE_SIGNING_POLICY.md',
  license: 'https://github.com/ghanenxra/Rusty-Photos/blob/main/LICENSE',
  issues: 'https://github.com/ghanenxra/Rusty-Photos/issues',
} as const;

export const NAV_ITEMS = [
  { id: 'overview', label: 'Overview', href: '#overview' },
  { id: 'gallery', label: 'Gallery', href: '#gallery' },
  { id: 'features', label: 'Features', href: '#features' },
  { id: 'faq', label: 'FAQ', href: '#faq' },
] as const;

export interface FeatureItem {
  id: string;
  icon: 'grid' | 'albums' | 'save' | 'backup' | 'theme' | 'recycle';
  title: string;
  description: string;
  detailType: 'views' | 'folders' | 'conflicts' | 'paths' | 'swatches' | 'keys';
}

export const FEATURES: FeatureItem[] = [
  {
    id: 'browse',
    icon: 'grid',
    title: 'Browse photos and videos',
    description:
      'Scroll a date-grouped gallery with search, date filters, sort controls, thumbnail resizing, and a zoomable photo viewer.',
    detailType: 'views',
  },
  {
    id: 'albums',
    icon: 'albums',
    title: 'Albums and favorites',
    description:
      'View phone folders as albums, see Favorites when the device exposes them, and choose which folders show in All Photos.',
    detailType: 'folders',
  },
  {
    id: 'save',
    icon: 'save',
    title: 'Save originals to PC',
    description:
      'Select single items, whole dates, or a drag marquee to copy original files with preserved timestamps and conflict handling.',
    detailType: 'conflicts',
  },
  {
    id: 'backup',
    icon: 'backup',
    title: 'Full-gallery backup',
    description:
      'Back up every photo and video into per-app directories on your PC without creating duplicate All Photos or All Videos folders.',
    detailType: 'paths',
  },
  {
    id: 'themes',
    icon: 'theme',
    title: 'Dark and light themes',
    description:
      'Switch between a charcoal dark palette, warm beige light mode, or follow your Windows theme automatically.',
    detailType: 'swatches',
  },
  {
    id: 'recycle',
    icon: 'recycle',
    title: 'Recycle bin and undo',
    description:
      'Press Del to stage items locally without touching your phone, undo with Ctrl+Z, and confirm before permanent deletion.',
    detailType: 'keys',
  },
];

export const STEPS = [
  {
    number: '01',
    title: 'Connect your phone',
    description:
      'Plug in your Android phone or iPhone via USB. Unlock the screen, then pick File transfer on Android or tap Trust This Computer on iPhone.',
  },
  {
    number: '02',
    title: 'Browse your gallery',
    description:
      'RustyPhotos scans read-only and displays All Photos, All Videos, Albums, and Favorites when exposed by the device.',
  },
  {
    number: '03',
    title: 'Save or back up to PC',
    description:
      'Copy selected originals with Rename, Skip, or Overwrite rules, or run a full per-folder backup straight from Settings.',
  },
] as const;

export const PRIVACY_PILLARS = [
  {
    title: 'Native Windows operation',
    description:
      'Written in Rust without Electron or a bundled browser. Uses Windows Portable Devices, WIC, and Media Foundation directly.',
  },
  {
    title: 'No telemetry or accounts',
    description:
      'Works offline by default with zero analytics, crash reporting, or sign-in. The only network call is an optional manual update check.',
  },
  {
    title: 'Local gallery caching',
    description:
      'Metadata and resized thumbnails stay on your PC under %LOCALAPPDATA%\\RustyPhotos\\ and can be cleared anytime from Settings.',
  },
] as const;

export interface FaqItem {
  id: string;
  question: string;
  answer: string;
  link?: { label: string; href: string };
}

export const FAQ_ITEMS: FaqItem[] = [
  {
    id: 'support',
    question: 'Which phones and Windows versions are supported?',
    answer:
      'RustyPhotos targets Windows 10 and Windows 11 (x64) and connects to Android phones over USB (MTP/WPD, or optional read-only ADB) as well as iPhones through Windows WPD with Apple Mobile Device Support. On iPhone, iOS only exposes the DCIM folder over USB—user albums and Favorites are not exposed by Apple.',
    link: { label: 'Read device compatibility notes', href: LINKS.deviceNotes },
  },
  {
    id: 'usb',
    question: 'What USB setup do I need on my phone?',
    answer:
      'Keep your phone unlocked while connecting. On Android, tap the USB notification and choose File transfer (or MTP). On iPhone, install Apple Devices (Microsoft Store) or iTunes, plug in over USB, and tap Trust This Computer. For HEIC/HEIF photos, install Microsoft Store HEIF Image Extensions if Windows cannot decode them yet.',
    link: { label: 'View setup details', href: LINKS.deviceNotes },
  },
  {
    id: 'readonly',
    question: 'Are my photos modified or deleted when browsing?',
    answer:
      'No. Browsing, indexing, thumbnail generation, and exporting to your PC are strictly read-only. Pressing Del only moves items to the local Recycle Bin inside RustyPhotos. Files are removed from your phone only when you open Recycle Bin and explicitly confirm Delete permanently.',
    link: { label: 'Read the privacy policy', href: LINKS.privacy },
  },
  {
    id: 'backups',
    question: 'How does full-gallery backup work?',
    answer:
      'Under Settings → Backup gallery to PC, choose a destination folder. RustyPhotos copies every photo and video organized into per-app directories (such as Camera, WhatsApp Images, or Telegram Images) without creating duplicate All Photos or All Videos folders. Background thumbnails pause while backups run, and you can cancel safely mid-transfer.',
  },
  {
    id: 'download',
    question: 'How do I download and verify RustyPhotos?',
    answer:
      'Download the latest portable Windows x64 executable from GitHub Releases—no installer required. Because current releases are unsigned while SignPath code signing is pending approval, Windows SmartScreen may show Unknown publisher on first launch. Compare the file hash against SHA256SUMS.txt on the release page before clicking More info → Run anyway.',
    link: { label: 'Open GitHub Releases', href: LINKS.releases },
  },
];
