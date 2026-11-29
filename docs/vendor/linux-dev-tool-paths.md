<!-- derived from: the upstream docs and source files linked below @ 2026-11-29 -->

# Developer-tool cache paths on Linux

The default Linux locations, with no environment overrides, of the caches the `rosie`
pack's macOS rules clean ([dev-tool-artifacts.md](dev-tool-artifacts.md) covers macOS).

## Paths that differ from macOS

| Item                    | Linux default                                                                | Source                                                                                                                                  |
|-------------------------|------------------------------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------|
| pip                     | `~/.cache/pip`                                                               | https://pip.pypa.io/en/stable/topics/caching/                                                                                           |
| Yarn v1                 | `~/.cache/yarn`                                                              | https://github.com/yarnpkg/yarn/blob/master/src/util/user-dirs.js                                                                       |
| Poetry                  | `~/.cache/pypoetry`, with `cache/` and `artifacts/`                          | https://python-poetry.org/docs/configuration/                                                                                           |
| VS Code user data       | `~/.config/Code`                                                             | https://code.visualstudio.com/docs/setup/uninstall                                                                                      |
| VS Code caches and logs | `CachedData/`, `logs/`, `CachedExtensionVSIXs/` under the user data folder   | https://github.com/microsoft/vscode/blob/main/src/vs/platform/environment/common/environmentService.ts                                  |
| VS Code `Cache/`        | Chromium's cache in Electron's session data, the user data folder by default | https://www.electronjs.org/docs/latest/api/app#appgetpathname                                                                           |
| JetBrains caches        | `~/.cache/JetBrains/<Product><Version>`                                      | https://www.jetbrains.com/help/idea/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html                          |
| JetBrains logs          | `~/.cache/JetBrains/<Product><Version>/log`, inside the caches               | same page                                                                                                                               |
| SwiftPM shared cache    | `~/.cache/org.swift.swiftpm`; `swift package purge-cache` works on Linux     | https://github.com/swiftlang/swift-package-manager/blob/main/Sources/PackageManagerDocs/Documentation.docc/Package/PackagePurgeCache.md |
| Homebrew                | prefix `/home/linuxbrew/.linuxbrew`; `brew cleanup` has no macOS-only note   | https://docs.brew.sh/Homebrew-on-Linux                                                                                                  |

## Paths the same as on macOS

`~/.npm`, `~/.yarn/berry/cache`, `~/.bun/install/cache`, `~/.bundle/cache`,
`~/.gradle/caches/modules-2/files-2.1`, `~/.gradle/wrapper/dists`, `~/.m2/repository`,
`~/.pub-cache`, `~/.cargo/registry`, `~/.cargo/git`.

## Gotchas

- VS Code's `Cache/` location rests on Electron's default session data folder, which
  its docs imply rather than state.
- JetBrains has no separate logs folder on Linux; the aggressive-only caches rule
  covers the logs.
