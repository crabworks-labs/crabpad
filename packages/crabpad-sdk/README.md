# CrabPad Native Vue SDK (Windows)

The exported directory contains the CLI and a sealed starter with the Rust/QuickJS host,
CSS compiler, Vue adapter and build tools. It is not a public registry release.

The SDK owns the Vue and QuickJS adapter in `vue-native/`, the shared compiler in
`build/`, the Node test runner in `testing/`, and project commands in `project/`.
The starter installs these same sources under `native/`. The compiler and project
receive the dependency directory at their entry points.

CrabPad and generated projects use the shared Vue compiler, Node test runner,
process budget, and asset tree copy. `build/build-pipeline.cjs` runs the stages
supplied by each project and stops at a failed stage. `crabpad-build.cjs` holds
the CrabPad project profile, including Cargo workspace checks, bundle sealing,
ZIP, the default Inno Setup installer and the release/ publish step. Generated
projects use the bundled native runtime and the same pipeline to run tests,
build, and assemble a standalone candidate.

From the CrabPad repository, run `npm run sdk:build` to compile and verify the SDK.
The verified local export is `packages/.artifacts/crabpad-sdk/`. It contains the
portable starter and a `crabpad/` profile with the prebuilt executables for this repository.
`npm run release` validates the export and uses the profile to build the application.
Rebuild the SDK when its inputs change. SDK verification has no overall deadline.
Application releases have a ten-minute deadline and run the application tests.

From outside the CrabPad repository, with Node 22.20 or compatible newer Node:

```text
node <sdk-directory>/cli/crabpad-sdk.cjs init <new-app-directory> [--template blank|desktop-shell]
cd <new-app-directory>
npm install
npm run dev
npm test
npm run package
```

Inside the new app, the exported `crabpad-sdk` CLI also accepts `dev`, `test`, `build`,
`run`, `package`, and `bundle` (generates Windows Inno Setup `.iss`, macOS `.app`, and Linux AppDir
distribution bundles from a verified standalone candidate). Both command styles use the same project implementation.
SDK repository suites live in `packages/crabpad-sdk/tests/`. The export includes the shared runner and template project tests.

The starter reads `crabpad.config.cjs`. Its `entry` may point to any regular project-local
`.vue` single-file component or `.js` module that default-exports a Vue component; the
starter uses `src/crabpad.vue`. Window, app, capability, and bundle metadata may be declared via
structured `window` (`title`, `width`, `height`, `minWidth`, `minHeight`, `maxWidth`, `maxHeight`,
`resizable`, `decorations`, `maximized`, `alwaysOnTop`, `visible`, `center`, `icon`), `app`
(`identifier`, `name`, `version`), `capabilities` (least-privilege allowlist: `window`, `windows`,
`clipboard`, `store`, `dialog`, `shell`, `app`, `events`, `invoke:<scope|command|*>`), and `bundle`
(`binaryName`, `publisher`, `copyright`, `targets`) sections; legacy top-level `title`/`width`/`height`
remain supported. At runtime, authors can use `globalThis.crabpad.{invoke,window,windows,events,clipboard,store,dialog,shell,app}`
or import from `crabpad-sdk/window`, `crabpad-sdk/host`, and optional frameless shell components
(`AppTitleBar`, `AppMenuBar`) from `crabpad-sdk/shell`. Each build writes the existing
`native.config.json` format into the generated runtime package. Existing projects without
`crabpad.config.cjs` continue to use their root `native.config.json` as the build configuration.

Put named `node:test` cases in `tests/**/*.test.{cjs,mjs,js}`. Packaging requires a
complete, unskipped test run before building; reports are retained under `target/verify/`.
`dev` remains fast and does not run all tests on every edit. The packaged app uses
the native executable, not Node. Local candidates still require clean-machine and
redistribution review; neither command uploads anything.
