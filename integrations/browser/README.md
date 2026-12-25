# Project Night Sky browser extension

Gives Project Night Sky exact control of the video on the page in front (YouTube, Netflix, any site with a
`<video>`), shows downloads on the island, and lets an app entry match a site by its address. One package works in Zen, Firefox,
Chrome, Edge, Brave, Vivaldi and Opera.

## What it adds

| Action | Does | Island shows |
| --- | --- | --- |
| `browser:seek:<s>` (knob preset `browser:seek` or `browser:seek:10`) | moves by seconds | the new time |
| `browser:speed` (knob preset, step 0.25) | playback speed 0.25× to 4× | `1.5×` |
| `browser:chapter` (knob preset) | next / previous chapter (YouTube chapters or description timestamps) | chapter and time |
| `browser:captions` | captions on / off | `Captions on` |
| `browser:play_pause`, `browser:restart` | the page's main video | `Playing`, `From the start` |

An app entry can also match a site: `match = { url = "youtube.com/watch" }`. The extension sends the
address of the tab in front without its query (`www.youtube.com/watch`), what YouTube's page shows
(which views are on, live, the speed), and each download's name and progress. All of it goes only to
Project Night Sky on this computer.

Commands go to the browser that is in front, to the frame with the biggest playing video (so an
embedded YouTube player on another site works too).

## Install

1. The installer registers the bridge for you. To do it by hand, run this with `nightsky.exe` from
   `%LOCALAPPDATA%\Project Night Sky`:

   ```
   nightsky native-host install
   ```

   It writes `%LOCALAPPDATA%\Project Night Sky\native\*.json` and points Zen/Firefox, Chrome, Edge and
   Brave at it (per user, no admin); Vivaldi and Opera read Chrome's entry.
   `nightsky native-host uninstall` removes it.

2. Load the extension:

   - **Chrome, Edge, Brave, Vivaldi, Opera:** open `chrome://extensions`, turn on Developer mode,
     Load unpacked, pick this folder. It stays installed. Its ID is always
     `idnocbgfhbghcaghdadbmkjekdpmiefi` (fixed by the `key` in the manifest), which is the ID the
     bridge allows.
   - **Zen, Firefox:** open `about:debugging#/runtime/this-firefox`, Load Temporary Add-on, pick
     `manifest.json`. A temporary add-on is removed when the browser closes. To keep it, sign it
     for free as an unlisted add-on and install the signed `.xpi`:

     ```
     npx web-ext sign --channel unlisted --api-key <JWT issuer> --api-secret <JWT secret>
     ```

     (keys from addons.mozilla.org > Developer Hub > Manage API Keys). Builds that allow
     unsigned add-ons (Developer Edition, Nightly) can instead set
     `xpinstall.signatures.required` to `false` in `about:config` and install a zip of this folder.

3. To check it, look at VS Code and browser extensions under Settings › Connections. It says whether a
   browser is connected.

## Files

- `background.js`: native messaging port to `nightsky.exe` (reconnects on its own), page address
  reports, routes commands to the right frame.
- `content.js`: finds the main video in a frame and runs the commands.
- `netflix.js`: Netflix only; seeks through Netflix's own player, because changing the video
  time directly stops Netflix playback.
