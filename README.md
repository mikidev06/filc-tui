# filc-tui

A terminal client for [Filc](https://filc.petrik.hu), the Petrik timetable site,
built with [Ratatui](https://ratatui.rs).

- **Timetable**: weekly grid for a class, teacher or room. Today's
  substitutions, cancellations and room changes are shown right in the grid.
- **Substitutions**: upcoming substitutions and cancellations.
- **Moved lessons**: lessons moved to another room or period.

Your last selection is saved in `~/.config/filc-tui/config.json`.

## Install

On Linux or macOS:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/mikidev06/filc-tui/main/install.sh | sh
```

This downloads a prebuilt binary to `~/.local/bin/filc-tui`. Set
`FILC_TUI_INSTALL_DIR` to install somewhere else, or `FILC_TUI_VERSION=v0.1.0`
to pin a version. Run the same command again to update.

Or build it yourself with `cargo install --git https://github.com/mikidev06/filc-tui`.

## Releasing

Push a version tag and GitHub Actions builds and publishes the binaries:

```sh
git tag v0.1.0 && git push origin v0.1.0
```

## Keys

| Key | Action |
| --- | --- |
| `s` or `/` | choose a class, teacher or room (Tab switches between them) |
| `1` `2` `3`, `Tab` | switch views |
| `←` `→` / `h` `l` | previous / next day (wraps across weeks) |
| `↑` `↓` / `j` `k` | move between periods, scroll lists |
| `[` `]`, `PgUp` `PgDn` | previous / next week |
| `t` | jump to today |
| `f` | lists: only the selected class/teacher/room, or everyone |
| `p` | lists: include past days |
| `r` | reload |
| `?` | help |
| `q`, `Esc` | quit |

Data comes from the site's public API (`/api/timetable/...`); no login needed.
