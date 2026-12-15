# Shared native. Setup v3 pilot

This branch checks the real product package against SDK commit
6ea46237316e0280f25d5ad70cd5cfb167760852. It does not modify production or
Preview publication, the in-app updater, app identity, recipe, or Windows defaults.
The candidate Setup executable stays in a disposable runner scratch directory.
Only actual HWND screenshots and a JSON receipt are uploaded as an Actions artifact.

Expected branch is pilot/setup-v3; the read-only workflow runs only on its explicit
push (or a dispatch after GitHub knows the workflow). It builds the normal app in
release mode for the existing SDK Preview installer, with the original companion
registration, licenses and retained configuration. A virtual GitHub-hosted desktop
is required. The script refuses when a stable Inno or Preview ARP record, running app,
known published path or existing component Catalog binding is present. It does not
attempt the other installer's removal. This is a runner guard, not a feature of the EXE.

The fixture proves these independently:

- Cancellation before install writes no app files, ARP or Catalog state.
- Real GUI install registers its exact binary, native Preview ARP, Catalog and valid
  Start menu link. Opening after setup is unchecked and the real app does not open.
- Quiet repair at the same version respects profile/file data, followed by an installed
  app operation. For Clip, this is its functional sample/history panel. For Flow, it
  exercises the actual transfer engine through Bridge, including byte equality.
- Quiet removal removes the owned package and shortcuts, preserving kept data.
  The existing recipe has no Catalog unregistration command; the receipt reports a
  lingering marker if present. Catalog ignores a marker whose binary no longer exists.
- It then seeds the official older SDK Preview at its known identity, checking exact
  GitHub-published SHA-256, never launching an older Inno installer. The interactive actual
  upgrade must show the expected version transition and retain profile/files after removal.

Prior public artifact: https://github.com/native-rs/flow/releases/expanded_assets/v0.3.2
Prior SHA-256: fc57700506a893b36e17274bcccb86f81c949b46f7444afdf0006b5695d3fd65
Current app is built from the given branch/commit. The receipt gives exact hashes of
the new installer, the SDK program, app binary and manifest. Successful CRC/packaging or
an image is not a recorded successful Windows run by itself.

## Not a stable Inno migration

Stable and SDK Preview are different install/ARP identities, but share the app's local
user data and one component binding. Two executable install paths do not isolate
Clip clipboard history / Win+V preference or Flow queue. A second same-id registration
can repoint Hub's catalog and the two installers can undo the wrong links/settings.
Never run this pilot alongside an existing install or relabel its EXE as a stable release.

The Inno version uses native.Flow_is1, an installation under Programs\\native\\Flow,
Windows 11 minimum-version check, and one shared queue. The Preview manifest keeps
patient=true, owns only native.Flow.Preview shell entries and a distinct Send To link.
The script does not claim that replacing production Flow during a pending transfer or
legacy Inno removal is safe. The final stable installer must keep the platform and
patient-transfer checks and verify any renamed registration or link.

Before offering a stable transition, design an explicit user-approved uninstall/migration
for the exact discovered Inno identity and its real install location. Verify no active
Clip use or Flow transfer, preserve and verify the actual app data, establish route and
shortcut ownership, and prove how rollback and uninstall are handled in both channels.
Keep installed stable packages on their current updater until that path and Hub handling
are tested; the pilot does not remove, add or reinterpret Inno updater flags.
