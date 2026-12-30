# Themes

A theme changes how all of Project Night Sky looks: the dock, the island, Start, the wheels, Alt+Tab, menus, the
mouse pointer and Settings. This page is for making one, and for the settings around it. The shapes and
their motion are in the code, so a theme can't break them.

Project Night Sky comes with twenty-five themes. The one it starts on is Graphite. Older ones are kept in the
source under [`themes/set-aside`](../crates/nightsky-theme/themes/set-aside), and Settings can add any of
those files as it is. Crystal is now Glass on Clear. Yours live in
`%APPDATA%\Project Night Sky\themes`, a folder each, and take effect the moment a file is saved. Settings › Themes
shows them all, and Make your own makes and edits them without touching a file.

Each theme also sets the mouse pointer: `pointer` picks one of eight designs, painted in the
theme's own colours. Pointers are replaced in memory and Windows' pointer settings are never
written, so turning Mouse pointers off, closing it or a crash all land back on your own. The
same switch covers the private pointers apps carry for common jobs, such as dragging a panel divider.

## A theme file

`themes\midnight\theme.json`:

```json
{
  "format": 1,
  "id": "midnight",
  "name": "Midnight",
  "author": "",
  "description": "One line about it.",
  "extends": "sumi",
  "modes": ["dark"],
  "accent": { "from": "theme" },
  "tokens": { "signal": "#4FD1FF", "island-material": "frost" }
}
```

A theme starts as the one it `extends` and changes only what it writes. A value can
name another (`"soft": "@ink"`), and a value added in a later version starts from one
every older theme already has, so themes don't go out of date.

- `modes`: `dark`, `light` or both. With both, the theme follows Windows unless you
  choose one under Settings › Themes, and
  `"dark": { "tokens": {...} }` and `"light": { "tokens": {...} }` write what differs.
- `accent`: `theme`, or `cover` to follow the album cover of what's playing, or
  `wallpaper` to follow the desktop picture. The colour moves only as far as it must to
  stay readable on that theme.

## What can go wrong

Nothing breaks. A wrong value is left out and noted, and the rest of the theme works. A
file that can't be read at all is listed in Settings with the reason, and Project Night Sky keeps
drawing the theme you had.

Some values are accepted but do nothing now, so that older files still read as they did:

- `island-top`: the island has one tint now.
- `wallpaper-transition` and `wallpaper-picker`: you choose these in Settings › Wallpaper › Picker and
  transitions now, for every theme.
- `start-style`: two styles are built, `deck` (Flight Deck) and `tribunal`. The other names,
  `schematic`, `armour`, `skyline`, `dive`, `orbit`, `visor`, `hive`, `console` and `folding`, are
  accepted and draw Flight Deck.

Settings measures every theme for reading, over the theme's own surfaces and over the
worst screens behind them, plain white and plain black. It lists what's hard to read
and can fix it in one click, changing as little as it can.

## Nothing is lost

Every save keeps the version before it in the theme's `.history` folder, and Settings
can bring one back. Removing a theme moves it to `themes-set-aside`. A theme is data
only: colours, numbers and font names, never code.

To share one, Save as one file writes a single `.nightsky-theme` file that holds what it takes
from your other themes.

## Making one with an assistant

Under Settings › Themes, Make one with an assistant copies a full description of this format, with
every value and the rules. Paste it into any chat assistant, save what comes back as a
`.nightsky-theme` file and add it with Add from a file. Project Night Sky sends nothing anywhere.

## A look is more than a theme

Settings › Themes has all of this on one page. At its top is your desktop as it looks now. Under it you
choose what to change: everything, or one part, such as the dock or the right-click menu. Then come
its colours, light or dark and its font, and the themes. A part you change keeps its look when the rest
changes, until you let it follow everything else again. Make everything the same does that for every part.

A theme you choose comes whole, in its own colours. If you had the wallpaper's colours, a colour of your
own or parts of other themes mixed in, what appears at the bottom of the window keeps them with one click.
A font you chose stays, and so does Dark or Light, unless the theme comes only the other way. Both work
in every theme: one that comes only light is turned dark, and the other way round.

Mix themes and Other apps are pages of their own, and the sounds are under Sound. `nightsky.toml` has
them like this, and each one left out changes nothing:

```toml
[appearance]
theme = "washi"
colour = "wallpaper"     # or "cover", "windows", or a colour like "#2F6FD8"
colour_all = true        # every colour follows it, not only the accent
mode = "sun"             # "light", "dark", "wallpaper", "sun" or "hours"; unset, the theme's, or as Windows is
                         # for one with both
light_from = "07:00"     # for "hours"
dark_from = "19:00"
mode_windows = true      # Windows goes light and dark with Project Night Sky
font = "Segoe UI"        # for words and titles; unset, the theme's
glass = "clear"          # "solid", "frosted", "clear" or how much shows through, 0 to 1; unset, the theme's own

[appearance.layers]      # parts of other themes: colour, glass, shape, motion, type, pointer, effects
motion = "sumi"

[appearance.parts.menu]  # a part with a look of its own: dock, island, wheel, menu, start, switcher
theme = "sortie"
colour = "#2F6FD8"       # and colour_all, layers and glass, as above
mode = "dark"            # or "light"; unset, light and dark with the rest
font = "Segoe UI"        # for its words and titles; unset, the theme's

[sounds]
pack = "glass"           # or "wood" or "console"; unset, silence
volume = 50

[exports]                # other apps in the same colours
terminal = true
vscode = true
windows_theme = true
```

A part with its own look takes nothing from the rest but Alt+Tab's, Start's and the menu's styles,
and light or dark when it doesn't say. Keep it as it is now writes the look there is at that
moment, a colour from the wallpaper as that very colour, so nothing changes until something else does.

Colours that follow something keep their lightness exactly, and only their hue and strength move, so
text reads as well as it did. A theme's own rules for that (`What can go wrong`, above) are checked
again on the result, and anything that falls short is moved until it passes.

A changed look is kept at once, and Undo takes it back. The look before goes back through the last
twenty. Ctrl+Alt+Shift+Backspace (`nightsky:plain`) draws everything in plain
Graphite, for a look you can't read; the same again brings yours back.

A vibe is a whole look in one file. Save this look, on the same page, writes a `.nightsky-vibe` file. It
holds all of the above but your light and dark, your font and the parts with their own look: the theme (and any of your own it is
made of), colours, parts, Alt+Tab's and Start's styles, and which sounds. It never holds programs,
mods, pictures, fonts or paths, and opening one takes nothing else from it.

## Signatures

A theme can carry a signature of its own: weather over the wheel, an ornament round its screen,
names that roll, type or ink themselves in, glitch tears, light trails, cables, a comet across
the island, print dots, a boil or veins (the Signature values below). With Motion on Calm, or on As
Windows is with Windows' animation effects off, none of them is drawn.

While a wheel moves, a signature adds at most about 0.7 ms to a frame. Weather, veins and the boil keep
moving while a wheel is left open. That wheel is then drawn 60 times a second, for about 80 to 110 ms of
drawing each second. The others cost nothing at rest. `nightskyd --cost <file>` measures them all.

To see every theme together, dark and light, `pwsh tools/gallery.ps1` draws them all with
nightskyd's own offline previews and writes a page to `target/gallery/index.html`.

## Every value

### Colours

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `ink` | colour | `#F6E7D8` | Text and icons |
| `soft` | colour | `#B9ADB5` | Secondary text |
| `dim` | colour | `#8A7F88` | Quiet text and labels |
| `signal` | colour | `#FF3A4C` | What is happening now: the marker, levels, the caret |
| `accent` | colour | `#FFB347` | Markings: LOCK ON, rules, warnings |
| `on-accent` | colour | `#120A06` | Text on the accent |
| `cool` | colour | `#62D0FF` | The other tone from the accent: what the dial has locked on to, where turning changes a value |
| `on-cool` | colour | `#06141C` | Text on the cool tone |
| `hazard` | colour | `#000000` | The other stripe of a hazard pair |
| `good` | colour | `#7CFF9A` | Good news: on, connected |
| `raise` | colour | `#17101A` | Small raised parts on a dark surface |
| `line` | colour | `#241820` | Quiet lines |
| `line-strong` | colour | `#3A2730` | Lines that must show, empty tracks |
| `outline` | colour | `#000000` | Cel outlines round every part |
| `impact` | colour | `#FFFFFF` | The flash of a chosen plate as it fires |

### Glass

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `material` | material | `frost` | What surfaces are made of: glass, frost, solid or amoled |
| `wheel-material` | material | `@material` | The wheel's disc |
| `island-material` | material | `@material` | The island |
| `panel-material` | material | `@material` | Panels, and tools that float over your work |
| `see-through` | number | `0.55` | How much of what's behind shows through, 0 to 1 |
| `frost` | colour | `#0E0911` | The tint over the blurred screen |
| `frost-strength` | number | `0.5` | How strong that tint is where nothing shows through, 0 to 1 |

### Armour

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `plate-shade` | colour | `#110A11` | Plates in shadow |
| `plate-lit` | colour | `#4A3748` | The tone laid over plates where light falls |
| `plate-lit-mix` | number | `0.5` | How strong that tone is, 0 to 1 |
| `plate-ink` | colour | `@ink` | Text and icons on plates |
| `plate-opacity` | number | `0.82` | How solid plates are where nothing shows through, 0 to 1 |
| `hot-shade` | colour | `#4A0D18` | The chosen plate in shadow |
| `hot-lit` | colour | `#8E1A2C` | The chosen plate in light |
| `hot-ink` | colour | `#FFFFFF` | Text and icons on the chosen plate |
| `hot-line` | colour | `#FF9AA2` | Fine lines on the chosen plate |
| `hot-opacity` | number | `0.94` | How solid the chosen plate is, 0 to 1 |

### Machine

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `bezel-shade` | colour | `#171017` | Bezel blocks in shadow |
| `bezel-lit` | colour | `#2A1F2A` | Bezel blocks in light |
| `machine` | colour | `#0C080D` | The bearing ring and dark machinery |
| `bolt` | colour | `#3A2B38` | Bolts and rivets |
| `screen` | colour | `#09060B` | Screens that show text |
| `screen-opacity` | number | `0.86` | How solid screens are where nothing shows through, 0 to 1 |
| `blade-shade` | colour | `#1D141C` | Shutter blades, one tone |
| `blade-lit` | colour | `#2A1E28` | Shutter blades, the other |

### Panels

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `panel` | colour | `#050307` | Panels and floating tools |
| `panel-opacity` | number | `0.72` | How solid they are where nothing shows through, 0 to 1 |
| `panel-edge` | colour | `@ink` | Their hairline rim |

### Island

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `island-form` | form | `clamp` | Its body: clamp, shutter, elbow or vee |
| `island-doors` | true or false | `true` | Doors that open on bigger changes |
| `island-top` | colour | `#120C16` | No longer used, kept so older themes read |
| `island-bottom` | colour | `#050307` | The island's tint at the bottom |
| `island-strength` | number | `0.56` | No longer used, kept so older themes read |
| `island-rim` | colour | `#FFFFFF` | The light along its edge |
| `island-sheen` | number | `0.1` | The light across its top, 0 to 1 |
| `island-solid` | colour | `@panel` | The island where nothing shows through |

### Dock

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `dock-form` | form | `@island_form` | The dock's body: clamp, shutter, elbow or vee |
| `dock-material` | material | `@island_material` | What the dock is made of: glass, frost, solid or amoled |
| `dock-strength` | number | `@island_strength` | No longer used, kept so older themes read |
| `dock-solid` | colour | `@island_solid` | The dock where nothing shows through |
| `dock-border` | colour | `@outline` | The line round the dock and the parts on it |
| `dock-border-width` | number | `@outline_width` | How thick that line is |
| `dock-indicator` | colour | `@signal` | The mark under an open app |
| `dock-indicator-front` | colour | `@hot_line` | The same mark under the app in front |

### Pointer

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `pointer` | pointer design | `blade` | The mouse pointer's design: brush, blade, wire, neon, armour, launch, console or fin |

### Switcher

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `switcher-style` | switcher style | `magazine` | The Alt+Tab style this theme brings, unless you choose another: flip (Flip 3D), cascade, riffle, fan, tunnel, magazine, bulkhead, drum, ink, rail, reactor, rider, dive or sortie |

### Wallpaper

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `wallpaper-transition` | wallpaper transition | `soft-wipe` | No longer used, kept so older themes read: the transition is chosen in Settings, Look, Wallpaper |
| `wallpaper-picker` | wallpaper picker | `strip` | No longer used, kept so older themes read: the picker's style is chosen in Settings, Look, Wallpaper |
| `wallpaper-glow` | colour | `@accent` | The glow and tint Project Night Sky's own wallpaper transitions add |
| `wallpaper-edge` | colour | `@signal` | The bright edge of Project Night Sky's own wallpaper transitions |

### Desktop

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `widget-frame` | widget frame | `none` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |
| `widget-ink` | colour | `#F7F3EE` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |
| `widget-ink-dark` | colour | `#15120F` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |
| `widget-accent` | colour | `@accent` | The mark on the clock shown when you're away |
| `widget-tint` | colour | `@panel` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |
| `widget-strength` | number | `0.45` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |
| `widget-radius` | number | `14` | How round the Project Night Sky window's corners are, 14 as Graphite has it |
| `widget-stroke` | number | `0` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |
| `widget-shadow` | number | `0.45` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |
| `clock-style` | clock style | `classic` | The style of the clock shown when you're away: classic, bold, poster, stack, script or tech |
| `clock-font` | font | `@font_display` | Its figures |
| `widget-layout` | widget layout | `clock@top-left+4,4` | No longer used, kept so older themes read: widgets take their look from the wallpaper and what you choose for them |

### Start

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `start-style` | start style | `deck` | The Start style this theme brings, unless you choose another: deck (Flight Deck) or tribunal. The older names schematic, armour, skyline, dive, orbit, visor, hive, console and folding still read, and draw Flight Deck |
| `start-shadow` | colour | `#030008` | The shadows Start's modules cast on what's behind them |
| `start-rim` | colour | `@line_strong` | The rim round Start's main screen; modules further back have a dimmer one |

### Right-click menu

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `menu-form` | menu form | `blades` | What the right-click menu is made of, unless you choose another: blades, ink, wings, trails, field, reactor, scope or console |

### Shape

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `outline-width` | number | `1.4` | Thickness of cel outlines |
| `tone-a` | colour | `@accent` | A first marking colour: console blocks, the armour's fin |
| `tone-b` | colour | `@signal` | A second marking colour |
| `tone-c` | colour | `@soft` | A third marking colour |
| `slot-palette` | colours | `` | A colour for each wheel slot, going round from the top, as colours with spaces between. With none, every slot is marked alike |

### Motion

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `motion` | motion | `snap` | How parts move: snap (stiff, a hard bounce, held in steps), heavy (slower, landing hard), glide (smooth, no bounce) or quick (light and fast) |

### Type

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `font-ui` | font | `Chakra Petch` | Everyday text |
| `font-display` | font | `Shippori Mincho B1` | Large titles |
| `font-mono` | font | `JetBrains Mono` | Numbers and readouts |
| `font-kanji` | font | `Yu Gothic UI` | Kanji |

### Effects

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `grain` | number | `0.12` | Film grain, 0 to 1 |
| `scanlines` | number | `0` | Lines across screens, 0 to 1 |
| `hazard-stripes` | true or false | `true` | Hazard stripes on the chosen plate |
| `kanji` | true or false | `true` | Kanji in the bezel and on the screen |
| `speed-lines` | true or false | `true` | Speed lines and a flash when choosing |
| `judder` | true or false | `true` | The jolt when the wheel locks into place |
| `corner-panels` | true or false | `true` | Panels in the corners of the screen |

### Signature

| Value | Kind | Default | What it changes |
| --- | --- | --- | --- |
| `atmosphere` | atmosphere | `none` | Weather over the wheel while it's open: none, rain, dust, ash, embers or leaves |
| `centre` | centre ornament | `plain` | The ornament round the wheel's screen: plain, iris, accretion, shield, halo, spiral or lens |
| `digits` | name change | `plain` | How the chosen thing's name changes: plain, nixie, type, sort or ink |
| `glitch` | true or false | `false` | Sliced, torn bands as the wheel opens and on each turn |
| `trails` | true or false | `false` | A trail of light behind the highlight as it moves |
| `cables` | true or false | `false` | Taut lines that pull each plate into place as the wheel opens |
| `comet` | true or false | `false` | A streak across the island when a notice arrives |
| `halftone` | number | `0` | Comic print dots over the wheel, 0 to 1 |
| `wobble` | true or false | `false` | The wheel boils slightly, like a hand-drawn frame |
| `veins` | true or false | `false` | Glowing lines that pulse across the wheel's disc |

