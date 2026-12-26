# Update channel of this fork

This build is a fork of WinRust. It must never take upstream's automatic updates: an upstream release would
silently replace the fork's changes with the stock build. The update mechanism itself (hourly SYSTEM task,
signed manifest, hash check, atomic swap) is unchanged; only its identity is the fork's own.

## How the separation works

- Release location: `RELEASE_BASE` in `common/src/install/updates.rs` (one constant) points at the fork's
  own repository. Upstream's location is kept as `UPSTREAM_RELEASE_BASE` only so it can be refused.
- Signing key: `update-key.pub` at the repository root is embedded at build time. While it still holds
  upstream's key (`UPSTREAM_UPDATE_KEY`), every update check refuses with "automatic updates are not set up
  for this build yet". That is the safe default: no key of our own, no updates, no silent overwrite.
- Channel name: a signed manifest may declare `channel arksea`. A manifest declaring another channel is
  refused even with a valid signature. Old manifests without the line stay acceptable, because the fork's
  own key already separates them from upstream.
- Notes: a signed `notes <one line>` line is shown before an update applies (manual check prompt, update
  state, install log). `scripts\release.ps1 -Notes "..."` writes its first line there.

## Turning updates on (owner only)

1. Create the fork's GitHub repository and point `RELEASE_BASE` and `scripts\release.ps1` (`$Repo`) and
   `scripts\publish.ps1` (origin check) at it. The placeholder is `arkseastudio/WinRust`.
2. Generate the fork's key pair on the owner's machine:

   ```powershell
   cargo build --release -p winrust-sign
   target\release\winrust-sign.exe keygen update-key.pub
   ```

   The private key lands in `%USERPROFILE%\.winrust\update-signing.key`. It never enters the repository.
   Back it up offline: losing it means installed copies can no longer be updated automatically (they would
   need a new installer carrying a new public key), and leaking it lets anyone forge a "genuine" update.
3. Commit the new `update-key.pub`, build, and publish with `scripts\release.ps1 vX.Y.Z -Notes "..."`.
   Versions must only ever increase; the updater refuses downgrades, so a mistaken old release cannot be
   taken back by publishing it again.

Note: `update-key.pub` is also the key that verifies the reviewed-mods list (`mods/verified.txt`). Replacing
it means upstream's signed mod list stops verifying until the fork re-signs its own list
(`scripts\sign-mods.ps1`). Unverified mods still work; they just lose the "checked" mark.

Upstream fixes are taken in by merging upstream at a pinned version, reviewing the diff, and publishing a
fork release. Installed copies never see upstream releases directly.

Scoop (`bucket/winrust.json`) is upstream's channel and is deliberately not updated by the fork's release
script.

## Safety around applying an update

- Before an update: settings (`%ProgramData%\WinRust`), journals and version markers are copied to
  `%ProgramFiles%\WinRust\backups\<version>-<time>`; the newest three generations stay.
- The previous exes stay as `<name>.exe.old` (two generations) and are not swept while the new version is
  unproven.
- `boot-state.txt` records the applied version as pending. The next hourly runs judge it: the new build
  running with its plugins applied confirms it; two checks that never see it running roll the previous
  files back (the replaced new files are kept as `.bad<time>`). A waiting Windows Update reboot never
  counts against it, and our own update is postponed while one is pending.
- Manual escape hatch: `WinRust.exe autoupdate rollback` restores the previous release's files at once.
- If the new `WinRust.exe` cannot start at all, the hourly task cannot judge anything either; run a
  downloaded installer and use `autoupdate rollback`, or rename `WinRust.exe.old` back by hand.
- Hourly self-check: replacements a Windows feature update put back to stock (Windows Search, Task
  Manager, Notepad/tools redirections) are reported in the install log and update state, never silently
  re-applied. Re-applying is the person's choice: reinstall the plugin, or leave stock Windows.
