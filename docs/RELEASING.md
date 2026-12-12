<!-- SPDX-FileCopyrightText: 2026 Hakoniwa -->
<!-- SPDX-FileCopyrightText: 2026 AiWithYou -->
<!-- SPDX-License-Identifier: MPL-2.0 -->

# Releasing Efude

Releases are built and published by the `CI` workflow
(`.github/workflows/ci.yml`) when a version tag (`v*`) is pushed.

## Steps

1. Set the version in the root `Cargo.toml` (`[workspace.package] version`
   and every internal `[workspace.dependencies]` version), using three
   numbers such as `0.3.0`; the MSI installer needs this form. Run
   `cargo build --release -p efude-app` to update `Cargo.lock`,
   and include its workspace package version changes in the commit.
2. Commit with a DCO sign-off and push, and wait until the `CI` run for that
   commit is green. If no run starts, use `gh workflow run CI --ref main`
   and check that the run's head SHA matches the commit being released.
3. Create and push the tag, for example `v0.3.0`:

   ```sh
   git tag -a v0.3.0 -m "Efude v0.3.0"
   git push origin v0.3.0
   ```

   If the fork shows no Actions run after the tag push, start the same CI
   workflow manually on that tag with `gh workflow run CI --ref v0.3.0`.
   Check that its Windows build and release jobs succeed before announcing
   the download.

   The maintainer's local `release.bat` (not in the repository) does the same
   after checking that everything is committed and pushed.
4. The tag's CI run builds on Windows, then the `release` job publishes a
   GitHub Release named `Efude v0.3.0` with:
   - `Efude-v0.3.0-windows-x64.zip` — portable build (`efude.exe`, license
     files, third-party notices and the user guide),
   - `Efude-v0.3.0-windows-x64.msi` — installer,
   - `THIRD_PARTY_NOTICES.txt`.

   Release notes are generated from the commits since the previous tag; edit
   them on the release page if needed.

Tags with a suffix (`v0.3.0-beta.1`) are published as pre-releases. If a run
fails without changing the source, rerun the failed jobs. If a source change
is needed after a tag has been published, publish a new patch version.
Keep published version tags fixed.

Before announcing a release, download its ZIP and MSI from GitHub. Check
the executable's FileVersion/ProductVersion, the MSI ProductVersion, the
source commit in `SOURCE.txt`, and the bundled user guide. Keep the MSI
UpgradeCode stable so existing installations can upgrade. Write concise
user-facing release notes, including changed file compatibility and any
separately installed requirements. FFmpeg is not bundled; MP4 export needs
an FFmpeg build with `libx264`, while AVI works without it.

## Local GPU display check

Run `cargo test -p efude-ui --lib tool_tests::gpu_ -- --nocapture` to verify
the display on a machine with a GPU. Look for the adapter name in the output.
The four-pixel comparisons share one device and pipeline per test process.
Each case uses a separate output texture and readback buffer. The cases cover
clipping over a tracing guide, dodge and burn at channel limits, and all 14
blend modes with translucent pixels in both blend spaces. If no adapter is
available, the log reports the skip.

## Publishing the engine crates to crates.io

The engine crates (`efude-core`, `efude-input`, `efude-stroke`,
`efude-brush`, `efude-canvas`, `efude-gpu`, `efude-io`, `efude-comic`) and
the `efude` crate that re-exports them are published under MIT OR Apache-2.0.
The UI and the app are not (`publish = false`).

1. Sign in at <https://crates.io> with the GitHub account and create an API
   token (Account Settings → API Tokens, scope `publish-new` and
   `publish-update`), then run `cargo login` and paste it when asked.
2. Check, then publish every crate in dependency order:

   ```sh
   cargo publish --workspace --dry-run
   cargo publish --workspace
   ```

A published version cannot be replaced (only yanked), so publish after the
release tag's CI run is green.

The maintainer's local `publish-crates.bat` (not in the repository) checks
that everything is committed and pushed, runs the dry run, asks, and then
publishes. Each crate carries its own `README.md`, `LICENSE-MIT` and
`LICENSE-APACHE` (copies of the files at the repository root; keep them in
sync).

## Windows release signing

The Windows CI workflow can sign the release executable and MSI before it packages the portable ZIP. Signing runs only for version tags (`v*`) and only when repository variable `WINDOWS_SIGNING_ENABLED` is set to `true`.

Configure these repository Actions secrets:

- `WINDOWS_SIGNING_CERTIFICATE_PFX_B64`: the base64-encoded code-signing PFX certificate.
- `WINDOWS_SIGNING_CERTIFICATE_PASSWORD`: the PFX password.

The certificate must be valid for code signing and trusted by Windows. The workflow uses SHA-256 file digests, RFC 3161 timestamps from DigiCert, and removes the temporary PFX after signing. Keep signing secrets unavailable to pull request builds. If signing is not enabled, CI still produces unsigned development artifacts; do not publish them as signed releases.
