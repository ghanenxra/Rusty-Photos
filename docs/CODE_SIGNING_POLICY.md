# Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

> Status: This repository is prepared for the SignPath Foundation open-source code signing program. Existing releases prior to approval (including `v1.3.0`) are unsigned; signed releases will begin after program approval and configuration.

## Scope

- Signed binaries are produced exclusively from this public repository (`ghanenxra/Rusty-Photos`) using GitHub-hosted `windows-latest` runners via [`.github/workflows/release.yml`](../.github/workflows/release.yml).
- Only RustyPhotos' own portable Windows executable (`RustyPhotos-<tag>-windows-x64.exe`) is submitted for signing. No third-party binaries or installers are signed under this policy.
- Every release publishes a matching `SHA256SUMS.txt` computed from the final published executable (after signing once SignPath is enabled).

## Team Roles

RustyPhotos is a single-maintainer open-source project licensed under the [MIT License](../LICENSE).

- **Authors / Committers:** Ghanendra Chakradhari (`ghanenxra`)
- **Reviewers:** Ghanendra Chakradhari (`ghanenxra`). External pull requests are reviewed before merging into `main`.
- **Approvers:** Ghanendra Chakradhari (`ghanenxra`). Only the maintainer listed above is authorized to trigger or approve production signing requests.

Maintainer accounts on GitHub and SignPath use multi-factor authentication (MFA).

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Full details are documented in [docs/PRIVACY.md](PRIVACY.md).

In summary:

- **No telemetry or tracking:** RustyPhotos contains no analytics, advertisements, crash reporting, or automatic background network requests.
- **Optional manual updates:** Under **Settings -> About**, clicking **Check for updates** or **Update** sends an HTTPS request solely to GitHub Releases for `ghanenxra/Rusty-Photos`, downloads the selected release executable and `SHA256SUMS.txt`, and verifies the SHA-256 hash before replacing the local binary.
- **Local storage only:** The SQLite index and thumbnail cache are stored locally under `%LOCALAPPDATA%\RustyPhotos\`. Clearing the thumbnail cache only deletes local files.
- **Device access:** Connected phones are accessed read-only during browsing, thumbnail generation, and export. Permanent deletion on a connected device occurs only when explicitly confirmed inside **Recycle Bin**.

## Security & Vulnerability Reporting

If you discover a security or signing issue, open a private security advisory on GitHub or report it through the repository's issues page at `https://github.com/ghanenxra/Rusty-Photos`.
