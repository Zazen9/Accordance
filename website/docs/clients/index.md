# Connect to Accordance

Ask your administrator for the server’s HTTPS address and version. For invite-only registration, open the full invite in your browser first. Sign in on desktop with the same account.

See **Licenses** in the site navigation for copyright notices and source availability. Desktop clients use FFmpeg under LGPL 2.1 or later in WebRTC. The separate v0.2.5 screen sharing libraries use GPL 2 or later on Linux and LGPL 3 or later on Windows.

## Web

Open the server address in a browser. The web client updates with the server. For calls and sharing, see [Browser features and permissions](docs.html?page=web%2Fbrowser-support.md).

## Linux desktop

From [GitHub Releases](https://github.com/Zazen9/Accordance/releases), choose the preview matching your server. Download `accordance-linux-SHA256SUMS` and the AppImage for your processor into the same folder. Run `uname -m` if unsure. Choose x64 for `x86_64` or ARM64 for `aarch64`.

In the download folder, verify the file. The command checks the downloaded architecture and skips the missing one.

```sh
sha256sum --check --ignore-missing accordance-linux-SHA256SUMS
```

Proceed only if your AppImage is listed as `OK`. On ARM64, substitute `accordance-linux-arm64.AppImage` in both commands.

```sh
chmod +x accordance-linux-x64.AppImage
./accordance-linux-x64.AppImage
```

## Windows desktop

Download `accordance-windows-x64-setup.exe` and its `.sha256` file from the same [GitHub release](https://github.com/Zazen9/Accordance/releases) as your server. In PowerShell, open the download folder and compare the two hashes.

```powershell
(Get-FileHash .\accordance-windows-x64-setup.exe -Algorithm SHA256).Hash
Get-Content .\accordance-windows-x64-setup.exe.sha256
```

The first line must match the hash before the filename on the second line, ignoring capitalization. Stop if they differ. The preview installer is unsigned, so Windows may display a SmartScreen warning.

## Desktop updates and the system tray

Enter the server’s HTTPS address to sign in. Open **Settings → About** to compare the client and server versions, **Check for updates**, or turn off **Launch at sign-in**. Choose **Update now** when a compatible installer is available.

On systems with a tray, closing the window keeps you connected, including to an active call. Choose **Show Accordance** to return or **Quit Accordance** to disconnect. Without a tray host, closing the window exits the app.

Desktop notifications cover direct messages and mentions. Choose **Status → Dynamic** if you want other members to see your game or Spotify track.

## Other platforms

Use the web client on macOS, iOS, or Android. Call and capture features depend on the browser and operating system.
