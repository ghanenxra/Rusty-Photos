# Privacy Policy

Effective date: 2026-12-21

RustyPhotos is an open-source Windows desktop application developed by Ghanendra Chakradhari (`ghanenxra`).

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

## Data Collection

- **No telemetry or analytics:** RustyPhotos does not collect, store, or transmit usage analytics, crash reports, advertising identifiers, or device fingerprints.
- **No accounts:** RustyPhotos does not require registration, sign-in, or cloud storage.
- **No automatic background network requests:** RustyPhotos runs fully offline by default.

## Optional User-Initiated Network Requests

The only network feature in RustyPhotos is the optional manual update check under **Settings -> About**:

- Clicking **Check for updates** sends an HTTPS request to `api.github.com` (`repos/ghanenxra/Rusty-Photos/releases/latest`) to compare the latest release tag with the running version.
- Clicking **Update** downloads the release executable and `SHA256SUMS.txt` from GitHub Releases (`github.com` / GitHub's release CDN) and verifies the SHA-256 checksum locally before replacing the binary.
- No personal data, file names, photo contents, or phone identifiers are sent in these requests.
- Standard HTTPS request metadata (such as your IP address and User-Agent) is handled by GitHub under [GitHub's Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-privacy-statement).

## Local Storage

To speed up incremental rescans and thumbnail display, RustyPhotos stores local files only on your PC under `%LOCALAPPDATA%\RustyPhotos\`:

- SQLite media index (`index.db`) containing file metadata (paths, sizes, timestamps, and thumbnails state) for connected devices.
- Resized thumbnail cache files.
- Application settings and local diagnostic log files.

This data never leaves your computer. You can remove the local thumbnail cache and reset thumbnail state at any time using **Settings -> Clear thumbnail cache**, or uninstall completely by deleting the executable and `%LOCALAPPDATA%\RustyPhotos\`.

## Connected Device Access

- Browsing, indexing, thumbnail generation, and PC export/backup access connected Android phones and iPhones strictly read-only.
- Deleting files on a connected phone occurs only when you explicitly confirm permanent deletion inside **Recycle Bin**.

## Changes to This Policy

Updates to this privacy policy will be published in this file at `https://github.com/ghanenxra/Rusty-Photos/blob/main/docs/PRIVACY.md`.

## Contact

For privacy questions or concerns, open an issue at `https://github.com/ghanenxra/Rusty-Photos/issues`.
