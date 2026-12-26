export const REPO = 'https://github.com/mrgnhnt96/midna';
export const REPO_API = 'https://api.github.com/repos/mrgnhnt96/midna';
// What a release can be downloaded for. The download page, the home page's buttons and
// the structured data all read this list, and the names in page titles come from it.
// Another system is one more entry here; prose in the home page, the docs and the download page's description is written by hand.
export const PLATFORMS = [
  {
    id: 'mac',
    name: 'Mac',
    // Ends the release file's name.
    asset: '.dmg',
    button: 'Download for Mac',
    needs: 'Macs with Apple Silicon, macOS 12 or later',
    os: 'macOS 12 or later',
    // Matched against the browser's user agent.
    userAgent: 'Macintosh',
    steps: [
      '<b>Open the DMG</b> from your Downloads folder.',
      '<b>Drag Midna into Applications.</b> It updates itself in place there.',
      '<b>Open Midna.</b> If macOS asks, allow it in <b>Login Items</b> so its daemon keeps your terminals running.',
    ],
  },
  {
    id: 'windows',
    name: 'Windows',
    asset: '-windows-x86_64.zip',
    button: 'Download for Windows',
    needs: '64-bit (x64) Windows 10 version 1809 or later, or Windows 11',
    os: 'Windows 10 version 1809 or later',
    userAgent: 'Windows NT',
    steps: [
      '<b>Extract the zip.</b> Right-click it in your Downloads folder and choose <b>Extract All…</b>',
      '<b>Run midna-app.exe</b> from the extracted <b>Midna</b> folder. The app isn’t code-signed yet, so Windows may show <b>Windows protected your PC</b>: click <b>More info</b>, then <b>Run anyway</b>.',
      '<b>Start Midna from the Start menu</b> from then on. The first run copies it into your user profile (no administrator rights needed), so you can delete the zip and the extracted folder.',
    ],
  },
  {
    id: 'linux',
    name: 'Linux',
    asset: '-x86_64.AppImage',
    button: 'Download for Linux',
    // A second file for the same system, offered beside the first and never started by itself.
    also: { asset: '-amd64.deb', button: 'Download the .deb', note: 'On Ubuntu or Debian you can take the .deb instead.' },
    needs: 'x86_64 Linux with glibc 2.35 or later, on X11 or Wayland',
    os: 'Linux x86_64 with glibc 2.35 or later',
    // Android says Linux too; the download page rules phones and Arm out first.
    userAgent: 'Linux',
    steps: [
      '<b>AppImage:</b> move it somewhere it can stay and let it run: <code>mkdir -p ~/Applications &amp;&amp; mv ~/Downloads/Midna-<span data-version>&lt;version&gt;</span>-x86_64.AppImage ~/Applications/Midna.AppImage &amp;&amp; chmod +x ~/Applications/Midna.AppImage</code>. It updates itself there. It needs FUSE (the <code>fuse3</code> package).',
      '<b>Or the .deb,</b> on Ubuntu or Debian: <code>sudo apt install ~/Downloads/Midna-<span data-version>&lt;version&gt;</span>-amd64.deb</code>. It tells you when a new version is out.',
      '<b>Open Midna</b> (<code>~/Applications/Midna.AppImage</code>, or from your list of apps). From then on its daemon starts when you sign in. Midna draws with Vulkan, so you need a Vulkan driver.',
    ],
  },
];
export const PLATFORM_NAMES = new Intl.ListFormat('en').format(PLATFORMS.map((p) => p.name));

// The site's download page, which starts the newest release's file for the visitor's system.
export const DOWNLOAD = '/download/';
// Not /releases/latest: GitHub leaves prereleases out of it, and betas are prereleases.
export const RELEASES = `${REPO}/releases`;
export const ISSUES = `${REPO}/issues`;
export const NEW_ISSUE = `${REPO}/issues/new/choose`;
// Shown when a page is shared. A versioned name, so a new image isn't hidden by caches.
export const SHARE_IMAGE = '/share-v1.png';
export const SHARE_IMAGE_WIDTH = 1200;
export const SHARE_IMAGE_HEIGHT = 630;
export const SHARE_IMAGE_ALT = 'The midna window with example data: projects and terminals in the sidebar, and a Claude Code terminal running a migration';
