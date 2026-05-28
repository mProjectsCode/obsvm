# obsvm

`obsvm` is a small Rust CLI for managing downloaded Obsidian `obsidian-*.asar`
builds and Linux installer versions.

It stores downloaded builds in `~/.local/share/obsvm`, stores configured install
targets in `~/.config/obsvm/config.toml`, and switches versions by copying a
cataloged `.asar` over the active `obsidian-*.asar` file in each target folder.
Installers are cataloged separately and the active installer controls the
managed `obsidian` command.

## Installation

Requirements:

- Rust and Cargo, installed from <https://rustup.rs/> or your system package
  manager.

From the repository checkout, run:

```sh
./scripts/install.sh
```

The installer builds the release binary and copies it to `~/.local/bin/obsvm`.
If `~/.local/bin` is not on your `PATH`, add it to your shell profile:

```sh
export PATH="$HOME/.local/bin:$PATH"
```

To install somewhere else:

```sh
OBSVM_INSTALL_PREFIX=/usr/local ./scripts/install.sh
```

You can also set `OBSVM_INSTALL_BIN_DIR` to choose the exact destination
directory. Verify the install with:

```sh
obsvm --help
```

## Basic usage

Add one or more install targets:

```sh
obsvm target add linux ~/.config/obsidian
obsvm target add windows-wsl /mnt/c/Users/<user>/AppData/Roaming/obsidian
```

Each target folder must contain exactly one `obsidian-*.asar` file. Existing
configs that point directly at an `.asar` file are still supported only when the
configured filename already matches the version being switched to.

Install a build from a local file, direct asset URL, Obsidian release tag, or
Obsidian release page URL:

```sh
obsvm build add ~/Downloads/obsidian-1.8.10.asar.gz --alias latest
obsvm build add 'https://example.com/obsidian-1.8.10.asar.gz'
obsvm build add v1.12.7
obsvm build add 'https://github.com/obsidianmd/obsidian-releases/releases/tag/v1.12.7'
obsvm build add v1.12.8 --use --target linux
```

Release tags and release page URLs are resolved from
`obsidianmd/obsidian-releases`; the release must contain exactly one `.asar` or
`.asar.gz` asset. Bare versions such as `1.12.7` are treated as `v1.12.7`.

Install and activate an installer independently from the `.asar` build:

```sh
obsvm installer add ~/Downloads/Obsidian-1.8.10.AppImage --alias stable-installer
obsvm installer add v1.12.7
obsvm installer add 'https://discord.com/api/download/Obsidian-1.12.7.AppImage'
obsvm installer use stable-installer
obsvm installer add v1.12.8 --use
```

Installer release tags and release page URLs also resolve from
`obsidianmd/obsidian-releases`; when a release contains multiple `.AppImage`
assets, `obsvm` selects the one matching the host CPU architecture. The active
installer is linked through `~/.local/share/obsvm/current` and registered as
`~/.local/bin/obsidian`. If that command already exists and is not managed by
`obsvm`, activation fails instead of overwriting it.

List and inspect builds:

```sh
obsvm status
obsvm build list
obsvm build info latest
obsvm target current linux
obsvm doctor
obsvm installer list
obsvm installer current
obsvm installer info stable-installer
obsvm target list
```

Switch one or all configured targets:

```sh
obsvm build use latest --target linux
obsvm build use 1.8.10-build.2 --all
```

Manage aliases:

```sh
obsvm build alias list
obsvm build alias set 1.8.10-build.2 latest
obsvm build alias remove latest
obsvm installer alias list
obsvm installer alias set 1.8.10-installer.1 stable-installer
obsvm installer alias remove stable-installer
```

Remove stored builds and clean up unreferenced files:

```sh
obsvm build delete 1.8.10-build.1
obsvm build delete latest --keep-store
obsvm build delete latest --force
obsvm build prune --dry-run
obsvm build prune
obsvm installer delete stable-installer
obsvm installer prune --dry-run
```

`build delete` deletes the catalog entry and its stored `.asar` file by default.
It refuses to remove a build that is currently active at a configured target
unless `--force` is passed. `target remove` only removes an install target; it
does not delete a cataloged build.
`installer delete` follows the same pattern for the active installer and
requires `--force` before removing it.

## Duplicate versions

Version numbers are not treated as unique. Every distinct file is identified by
its SHA-256 hash and receives a sequence ID such as `1.8.10-build.1`,
`1.8.10-build.2`, or `unknown-build.1`.

If the active Obsidian `.asar` in a target folder is not already cataloged,
`obsvm build use` preserves it in the catalog before replacing it.
Switched builds are written as `obsidian-VERSION.asar`, using the cataloged
version of the selected build. Builds with an unknown version are not switched
to folder targets because there is no accurate versioned filename to use.
If an active installer exists and the selected `.asar` version is older than the
installer version, `obsvm build use` prints a warning but still switches. The
installer determines the Electron/installer version; the `.asar` determines the
Obsidian app version.

When run interactively, `obsvm build add` asks for the version, defaulting to the
version inferred from the filename or GitHub release tag. GitHub release
installs automatically use that version as the alias unless `--alias` is passed.
After an install, `obsvm` asks whether to switch the configured target
immediately. If multiple targets are configured, it asks whether to switch all
of them. Pass `--use` to `build add` or `installer add` to activate the added
artifact without an interactive prompt.

Downloads are streamed to disk with a 512 MiB compressed limit. Cataloged
`.asar` files are capped at 1 GiB after decompression, and cataloged installers
are capped at 512 MiB.

For testing or portable use, set `OBSVM_HOME` to keep catalog, config, and builds
under a single directory.
