# Troubleshooting

## I can open the website but can't sign in

Open your actual server's HTTPS address. The project website links to documentation and release files. If sign-ups are closed, ask an administrator for a fresh invite and open the full invite link before trying to sign in.

## The web client loads but live chat disconnects

Check that the reverse proxy forwards WebSocket upgrades to the Accordance service and uses an adequate read timeout. A successful HTTP health check can coexist with a broken WebSocket connection. See the [reverse proxy guide](https://github.com/Zazen9/Accordance/blob/main/docs/REVERSE_PROXY.md).

## Chat works but calls stay connecting

Check that clients can resolve the WebRTC announced hostname and reach the configured media port. The default is `40000` on both TCP and UDP. Publish it directly from the container and forward it through your firewall or router. Test from a second network to distinguish a public forwarding issue from a LAN routing issue.

## I can join a call, but others can't hear me

Check that you're unmuted and the browser can access the selected microphone. If another participant also can't hear or receive screen shares, check the media port steps above.

## The Linux app closes the share settings but no screen picker appears

On Wayland, your desktop opens the screen and window picker. If you switched desktops while signed in, the desktop portal may still be running on the previous display.

In v0.2.5, **Share** can light up while the picker is still waiting for you to choose a source. If the button is lit, click it once to stop the pending share.

On systems with systemd, run these commands in a terminal on the desktop where you use Accordance. The first pair of values identifies your desktop and display. The second pair identifies the portal's.

```sh
printf 'XDG_CURRENT_DESKTOP=%s\nWAYLAND_DISPLAY=%s\n' "$XDG_CURRENT_DESKTOP" "$WAYLAND_DISPLAY"
pid=$(systemctl --user show xdg-desktop-portal.service -p MainPID --value)
if [ "$pid" -gt 0 ]; then
    grep -zE '^(XDG_CURRENT_DESKTOP|WAYLAND_DISPLAY)=' "/proc/$pid/environ" | tr '\0' '\n'
fi
```

If the portal shows the old desktop or display, finish any screen shares in other apps first. Restarting the portal can interrupt them. Run `systemctl --user restart xdg-desktop-portal.service`, then try **Share** again.

If the values still differ, save your work, log out of all desktop sessions and sign back into the desktop you want to use.

## The Claim server form is missing

The form appears after sign-in on an unclaimed Rust server. If an owner already claimed it, ask that owner for access. Check that the web client and server came from the same image if you are testing a new deployment.

## How do I know the container is running?

Check the container logs and request `/healthz` on the server. Then sign in and join a call to verify the WebSocket and media paths. Share only redacted logs when asking for help.
