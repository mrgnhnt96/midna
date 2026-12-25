export const REPO = 'https://github.com/mrgnhnt96/midna';
export const REPO_API = 'https://api.github.com/repos/mrgnhnt96/midna';
// The site's download page, which starts the newest release's DMG.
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
