# Glass

Glass puts Windows' own see-through materials on other apps' windows: a blurred or tinted backdrop, a dark
title bar, round or square corners, and colours for the border and title bar. It's off until you turn it on
under Windows › Glass. Even then, only the apps you add get it, unless you turn on All other apps.

## From outside

This is all Glass does unless you ask for more. Project Night Sky asks Windows for the look through the window's frame
and puts nothing into the app.

It leaves these alone: games, windows that fill the screen, Project Night Sky's own windows, and anything under Never
changed. While Windhawk's Translucent Windows mod is on, Glass holds off and says so.

Turn Glass off, or quit Project Night Sky, and each window gets its own backdrop, title bar and corners back. Border and
title bar colours can't be read from Windows, so those go back to the app's defaults.

## Inside an app

Most apps paint their own background over the glass, so it only shows in the title bar. For an app you
choose, Project Night Sky can load its own DLL into that app, which makes plain backgrounds clear and keeps text
readable.

**Use this at your own risk.** It changes how the app draws, so it can make one look wrong or crash. Use it
only for apps you can restart without losing work.

Project Night Sky never loads it into:

- games, or anything with anti-cheat;
- Windows' own and protected processes, and Explorer;
- apps run as administrator, Store apps in a sandbox, and 32-bit apps;
- browsers, and apps built on Chrome, Electron, Firefox or WinUI;
- apps that refuse code from outside.

If an app crashes twice soon after, the inside layer turns itself off for that app and the island says so.
Settings lets you allow it again.

**To take it out of every app at once:** press Ctrl+Alt+Shift+G, use Stop it everywhere in Settings, or
pause or quit Project Night Sky.
