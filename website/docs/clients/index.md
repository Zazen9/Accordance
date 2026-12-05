# Connect to Accordance

## Web

Open the HTTPS address of the server you want to join. If your administrator provided an invite, open the invite link first and sign in from that page. See [Web client](docs.html?page=web%2Findex.md).

## Linux desktop

Check [GitHub Releases](https://github.com/Zazen9/Accordance/releases) for the x64 or ARM64 AppImage. If the release provides a SHA-256 checksum, verify it against the downloaded file before opening it.

From the download directory:

```sh
chmod +x accordance-linux-x64.AppImage
./accordance-linux-x64.AppImage
```

Enter the server's HTTPS address and your sign-in details. For invite-based registration, follow the invite link in your browser first, then use the same account on the desktop client.

On ARM64, use `accordance-linux-arm64.AppImage` in both commands.

## Windows desktop

Download `accordance-windows-x64-setup.exe` from [GitHub Releases](https://github.com/Zazen9/Accordance/releases), verify the release checksum, and run the installer. This preview build is unsigned, so Windows may display a SmartScreen prompt.

## Other platforms

Use the web client on macOS, iOS, or Android, subject to the browser’s supported call and capture features.
