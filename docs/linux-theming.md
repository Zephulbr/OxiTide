# OxiTide in your desktop's colours (Linux)

From 2.1 OxiTide can follow the colours of your Linux desktop in two ways, both in **Settings → Appearance**:

- **Accent color → System:** buttons, links and highlights in your desktop's accent, in Atmosphere, Glass and Studio.
- **Studio → Tone → Desktop:** Studio's background, surfaces and text in your desktop's colours too, light or dark.

Both change while OxiTide runs. Every colour is checked for contrast first. One that could not be read is made lighter or
darker; a background stays as it is unless no text could be read on it.

## Where the colours come from

**Colors from** in the same place chooses the source. *Auto* takes the first that has colours:

1. your colour file (below);
2. the accent your desktop reports through its portal (GNOME, KDE, Cinnamon);
3. in a Plasma session, KDE's colour scheme (`~/.config/kdeglobals`);
4. your GTK 3 theme, with your own `~/.config/gtk-3.0/gtk.css` on top.

A tool that already themes GTK 3 apps needs nothing more. The AppImage cannot see your GTK theme, so there the colour file
is the way.

## The colour file

`~/.config/oxitide/colors.toml` (OxiTide Preview: `~/.config/oxitidepreview/colors.toml`). OxiTide reads it and never
writes it.

```toml
mode = "dark"            # "dark" or "light"; without it, the background decides
background = "#1a1b26"
surface = "#24283b"      # panels and cards
text = "#c0caf5"
text_muted = "#9aa5ce"
accent = "#7aa2f7"
line = "#414868"
error = "#f7768e"
success = "#9ece6a"
warning = "#e0af68"

# Optional: these go before the ones above while your desktop is light (or [dark], dark).
[light]
background = "#e1e2e7"
text = "#3760bf"
accent = "#2e7de9"
```

- Every key is optional. `background` alone is enough for the Desktop tone, and `accent` alone for the accent.
- Colours are `#rrggbb` or `#rgb`. A key that is unknown or not a colour is ignored.
- If the file has a mistake, its last good colours stay, and Settings names the line.
- Write the file itself, not a link to one elsewhere: OxiTide watches this file, and does not notice a change behind a
  link.

## Templates

Not tried with the tools themselves yet; please report what does not work.

**matugen** (also DankMaterialShell, which uses matugen's templates). In `~/.config/matugen/config.toml`:

```toml
[templates.oxitide]
input_path = "~/.config/matugen/templates/oxitide.toml"
output_path = "~/.config/oxitide/colors.toml"
```

and `~/.config/matugen/templates/oxitide.toml`:

```toml
mode = "{{mode}}"
background = "{{colors.surface.default.hex}}"
surface = "{{colors.surface_container.default.hex}}"
text = "{{colors.on_surface.default.hex}}"
text_muted = "{{colors.on_surface_variant.default.hex}}"
accent = "{{colors.primary.default.hex}}"
line = "{{colors.outline_variant.default.hex}}"
error = "{{colors.error.default.hex}}"
```

**pywal.** `~/.config/wal/templates/oxitide.toml`:

```toml
background = "{background}"
text = "{foreground}"
accent = "{color4}"
error = "{color1}"
success = "{color2}"
warning = "{color3}"
```

pywal writes the result to `~/.cache/wal/oxitide.toml`. Copy it over after each run, for example from the script given to
`wal -o`:

```sh
cp ~/.cache/wal/oxitide.toml ~/.config/oxitide/colors.toml
```
