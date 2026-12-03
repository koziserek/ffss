# Putting ffss in the Microsoft Store

The Store takes ffss as an MSIX package, which `build.ps1` here makes
from `ffss-app.exe`, and the MSIX workflow
(`.github/workflows/msix.yml`) on GitHub's Windows runners. The release
on GitHub keeps its `.zip` as before: the Store is a second way to get
ffss, which also updates it.

Joining the Store as a developer costs nothing for a person (since
September 2025) and for a company (since May 2026). The Store signs the
package itself, so no certificate has to be bought.

## Once

1. **An account.** Sign up at https://storedeveloper.microsoft.com with
   a Microsoft account, as an individual. It asks for a name, an address
   and a check of who you are (a photo of an ID and a selfie).
2. **The name.** In Partner Center, Apps and games > New product > MSIX
   or PWA app, reserve the name `ffss`. If it is taken, a name such as
   `ffss file manager` does too: the program keeps calling itself ffss.
3. **The identity.** Under the app, Product management > Product
   identity, are `Package/Identity/Name`, `Package/Identity/Publisher`
   and `Package/Properties/PublisherDisplayName`. Put them into the
   repository's variables (Settings > Secrets and variables > Actions >
   Variables) as `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER` and
   `MSIX_PUBLISHER_DISPLAY_NAME`, exactly as written there. They are not
   secret.

## Each release

1. After `./release-nix.sh --publish` has pushed the tag, the MSIX
   workflow runs for it. Take `ffss-<version>-x64.msix` from the run's
   files (Actions > MSIX > the run > Artifacts; it comes zipped).
2. In Partner Center, start a submission for ffss and upload the
   `.msix` under Packages. The rest of a submission is kept from the last
   one, so later releases are only this step and Submit.

The version in the package is ffss's with its first number one higher
(0.25.0 is 1.25.0.0), since the Store refuses a version that starts
with 0 and the last number is the Store's own.

## The first submission

Partner Center asks for these once, and keeps them:

- **Pricing and availability:** free, and the markets (all of them is
  the default).
- **Properties:** the category, Utilities & tools.
- **Age ratings:** a questionnaire. ffss has no content of its own, no
  chat and no purchases.
- **Store listing:** a description (the start of the README fits), and
  at least one screenshot, 1366×768 or larger. The ones under
  `packaging/flatpak/screenshots` can serve if they are of the Windows
  look, or take new ones on Windows.
- **Privacy policy:** the Store asks for a link when an app can reach
  personal data. ffss reads the user's files and reaches servers the
  user names (SFTP), and sends nothing anywhere itself; a short page
  saying so (for example a `PRIVACY.md` in the repository, linked) answers
  it.
- **Submission options > restricted capabilities:** the reason for
  `runFullTrust`, below.

### Why ffss asks for runFullTrust

Ready to paste:

> ffss is a desktop file manager (a Win32 program written in Rust), not
> a UWP app. Like File Explorer, it lists, previews, copies, moves,
> renames and deletes the user's files on every drive, opens them with
> the programs the user chose, and has a terminal pane that runs the
> user's shell (PowerShell or cmd) in the folder being shown. All of
> this needs the program to run as a normal desktop process with the
> user's own rights, which is what runFullTrust is. It asks for no
> other restricted capability, does not elevate itself, and installs
> nothing outside its package.

## What works differently from the .zip

Check these on a Windows machine with the package installed from the
run (see "Trying it" below) before the first submission:

- **Jobs as the administrator** (README, "As the administrator"). ffss
  starts a second copy of itself through Windows's question for the
  administrator. A packaged program may not be allowed to do that without
  the `allowElevation` capability, which the Store gives only rarely. If
  it fails, the job says so and nothing else is harmed; the Store build
  may then have to leave that command out.
- **Its own files.** What ffss keeps in `%LOCALAPPDATA%\ffss` (the table
  of names, the state of the window) is redirected by Windows into the
  package's own folder, and goes away when the package is removed. The
  `.zip`'s ffss and the Store's do not share it.
- **HEIC pictures.** The package is built with the default features, so
  it decodes HEIC (HEVC) pictures, as the `.zip` does. HEVC is under
  patents in some countries (see `crates/ffss-app/Cargo.toml`). Building
  with `--no-default-features` in the workflow leaves it out.
- **`ffss` in a terminal** starts the Store's ffss, from any folder
  (an app execution alias), and `ffss some\folder` opens that folder.

## Trying it

The `.msix` is not signed, so Windows does not install it as it is. On
a machine in developer mode (Settings > System > For developers),
unpack it and register the folder:

```powershell
& "${env:ProgramFiles(x86)}\Windows Kits\10\bin\<version>\x64\makeappx.exe" unpack /p ffss-1.25.0.0-x64.msix /d ffss-msix
Add-AppxPackage -Register ffss-msix\AppxManifest.xml
```

ffss is then in the Start menu as the Store would put it.
`Get-AppxPackage *ffss* | Remove-AppxPackage` takes it away. The MSIX
workflow does the same on its runner for each run.
