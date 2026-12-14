# Releasing kkode

kkode is open source under the MIT License. Installers are published in this
repository’s GitHub Releases. kkode does not update itself: install a newer build
over the old one.

## One-time setup

The workflow uses the built-in `GITHUB_TOKEN` with `contents: write` for the
release job; no separate release repository token is needed. Configure the macOS signing secrets below.

## Publishing a release

1. Bump `version` in `Cargo.toml`, run `cargo check` so `Cargo.lock` matches,
   commit both, and push to `master`.
2. Tag that commit `v<version>` and push the tag:

   ```sh
   git tag v0.2.2 && git push origin v0.2.2
   ```

The **Desktop builds** workflow then:

- checks the tag matches the Cargo version;
- on macOS, imports the Developer ID certificate into a temporary keychain,
  signs the app, then signs, notarizes and staples the DMG and checks it with
  Gatekeeper (`spctl`);
- creates a release for the tag in this repository with the DMGs, `.deb`,
  archives and checksums.

Every desktop job must pass for the release job to run.

To check signing and notarization without publishing, open **Actions >
Desktop builds > Run workflow** and tick **sign**. The signed DMG appears in that
run's `kkode-macos-*` artifacts.

## macOS signing secrets

Set these repository secrets (Settings > Secrets and variables > Actions, or
`gh secret set NAME`). Never commit them or paste them into chat.

| Secret | What it is |
|---|---|
| `MACOS_CERTIFICATE_P12` | The **Developer ID Application** certificate and its private key, exported from Keychain Access as `.p12`, base64-encoded |
| `MACOS_CERTIFICATE_PASSWORD` | The password chosen when exporting that `.p12` |
| `MACOS_SIGN_IDENTITY` | The identity name, e.g. `Developer ID Application: <Name> (<TEAMID>)` (`security find-identity -v -p codesigning` lists it) |
| `APPLE_API_KEY_P8` | Contents of an App Store Connect API key file (`AuthKey_<id>.p8`) |
| `APPLE_API_KEY_ID` | That key's ID |
| `APPLE_API_ISSUER_ID` | The issuer ID shown above the keys list |

Export the certificate: Keychain Access > login > My Certificates > right-click
**Developer ID Application: ...** > Export, as `.p12` with a password. Then:

```sh
base64 -i Certificates.p12 | gh secret set MACOS_CERTIFICATE_P12
gh secret set APPLE_API_KEY_P8 < AuthKey_XXXXXXXXXX.p8
```

Create the API key in App Store Connect > Users and Access > Integrations >
App Store Connect API > Team Keys, with the **Developer** role. Apple lets you
download the `.p8` only once. Delete the local `.p12` and `.p8` copies after
storing them.

## App size

kkode is built for speed, not size: don't trade performance for a smaller app. Two
things keep it smaller without changing how kkode runs:

- The license notices are zipped.
- On macOS, packaging stops if the program in the finished app is for the wrong
  kind of Mac.

macOS builds print the installed size and the biggest files. The download (the
DMG) is compressed, so it's much smaller than the installed app.

## License files

`packaging/notices.py` writes `THIRD-PARTY-NOTICES.txt` and
`RUST-STANDARD-LIBRARY-NOTICES.html` for the platform being built, and
`package.py` puts them, zipped as `THIRD-PARTY-NOTICES.zip`, in every package: in `kkode.app/Contents/Resources` on macOS,
next to the program on Windows, and in `/usr/share/doc/kkode` in
the `.deb` and tarball. Packaging fails if a dependency's license isn't in
`ALLOWED` or its text is missing. Review the license before adding it to `ALLOWED`.

MPL-2.0 crates must stay unmodified, or the modified source has to be published.

Every package also includes the project’s MIT `LICENSE`.

## Local packaging

`python3 packaging/package.py` builds the packages for the current OS into
`target/packages`. On macOS it needs `dmgbuild` (`python3 -m pip install dmgbuild`), which lays out the
DMG's drag-to-Applications window. The window's background is
`packaging/dmg/background.png` (and `@2x`); edit `background.html` and run
`packaging/dmg/render_background.sh` (needs Google Chrome) to regenerate it. On
macOS it signs and notarizes when these are set: `KKODE_MACOS_SIGN_APP_IDENTITY`,
`KKODE_MACOS_NOTARY_PROFILE` (made with `xcrun notarytool store-credentials
kkode-notary ...`; names need 3+ characters) and `KKODE_MACOS_KEYCHAIN`.

## Not done yet

Windows builds are not Authenticode signed, so SmartScreen warns on first
launch.
