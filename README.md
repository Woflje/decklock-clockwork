# DeckLock Clockwork

Clockwork adds a live clockwork scene to DeckLock 0.3.6. Type your password and press Enter. The copper and cyan gears advance together as you type.

Note: Currently only tested and scripted for Arch Linux.

<center>
<img src="assets/clockwork/decklock-clockwork-wireframe-preview.gif" alt="Clockwork preview" width="70%">
</center>

## Build and preview

Install Git, Rust 1.93 or later, pkg-config, and DeckLock's native build dependencies. These include GTK4, GTK4 Layer Shell, GStreamer development libraries, Linux-PAM, and the GLib build tools. See the [upstream DeckLock build and compatibility notes](https://github.com/yan-vidal/DeckLock#development) for platform details.

Run these commands from the checkout:

```bash
./build.sh
./run --preview
```

Clockwork reads [clockwork.toml](clockwork.toml) at launch. Set `CLOCKWORK_CONFIG=/path/to/settings.toml` to use a different file.

## Install the binary and config

After building, copy the two runtime files. Keep any custom wallpaper outside the checkout and use its absolute path in the copied TOML.

```bash
install -d ~/.local/bin
install -m 755 .build/bin/decklock ~/.local/bin/decklock-clockwork
install -m 644 clockwork.toml ~/.local/bin/clockwork.toml
~/.local/bin/decklock-clockwork --config ~/.local/bin/clockwork.toml --preview
```

If your Sway binding already runs `exec $lock`, point it at the installed files:

```sway
set $lock ~/.local/bin/decklock-clockwork --lock --config ~/.local/bin/clockwork.toml
```

Save the config and run `swaymsg reload`. The two installed files can run without the checkout. The build's shared library dependencies and PAM service still need to be installed.

## Customize

Edit [clockwork.toml](clockwork.toml) and restart the preview or lock again to see your changes. Appearance settings apply without rebuilding.

- Gears and waves animate continuously by default when enabled. Set `gears_idle = false` or `waves_idle = false` to move those layers only in response to input.
- `max_fps` defaults to 30 and accepts values from 1 to 240. It caps the scene and dial frame rates during motion.
- Set `reaction_strength` (0.0–4.0) to scale gear travel and wave pulses, and `reaction_duration` (0.1–10.0) to scale playback time. Both default to `1.0`. For example, `reaction_duration = 0.5` plays the same turn in half the time. Each new input reaction replaces the previous one.
- `animation_output = "auto"` is the default. Under Sway, Clockwork prefers the first connected output assigned to workspace 1 in the loaded config. It can also use the output where workspace 1 is already open. If neither resolves to a connected monitor, Clockwork uses the first monitor reported by Wayland. Set it to `"all"` or use a connector name from `swaymsg -t get_outputs`. Other outputs stay locked with a static background and still accept the password.
- Use `[clockwork.elements]` to switch the waves, foreground cogs, rear cogs, oversized background cogs, gear glow, dial, clock, and date independently.
- Set `cog_style = "wireframe"` under `[clockwork]` for thin, unfilled gears on every layer, including the unlock dial. This skips gear gradients, glow, and decorative rings. The "metal" style can be a bit laggy.Set `wire_color = "#RRGGBB"` for one custom line color, or use `wire_palette = true` without `wire_color` to use the gear palette.
- Set `wallpaper` to your own image.

Every launch generates a different gear layout, with varied tooth counts, sizes and tones blended from the configured gear colors. At the moment, all monitors show the saam thing.

## Rendering on laptops

Set `render_backend` under `[clockwork]` and restart:

| Value | Rendering behavior |
| --- | --- |
| `"hybrid"` (default) | At native resolution with GPU compositing, GTK rotates and composites cached wireframe gear textures. At a reduced `render_scale`, Cairo rasterizes the animated backdrop into a smaller image. GTK uses its normal window renderer, typically GPU accelerated. |
| `"cpu"` | GTK uses its software Cairo renderer for the whole window. The desktop compositor may still use the GPU to present the window. |
| `"auto"` | The backdrop draws directly at native resolution and GTK chooses the window renderer. |

`render_scale` defaults to `1.0` (native resolution) and accepts values from `0.25` to `1.0`. It applies to the animated backdrop in hybrid and CPU modes. At a reduced scale, the raster is also capped at 1440 pixels on its longest side. The clock, dial, and login controls retain their normal resolution.

Explicit settings take precedence over defaults. If you previously opted into a reduced scale, set `render_scale = 1.0` in your config to restore native resolution.

## Upstream dependency

[decklock.lock](decklock.lock) pins the DeckLock repository and commit. `./build.sh` fetches that commit into the ignored `.build/` cache, applies [the integration patch](patches/decklock-integration.patch), and adds Clockwork's renderer from [overlay/](overlay/). Cargo builds the result with DeckLock's pinned lockfile. The fetched source and built binary live in `.build/`. Use `./build.sh --rebuild` to invoke Cargo again for the same source.

To locate the assembled source:

```bash
./build.sh --prepare
```

To update DeckLock, change the commit in `decklock.lock` and rebuild. A patch conflict stops the build so the integration can be rebased and reverified.
