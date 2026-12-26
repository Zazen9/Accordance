# Troubleshooting

## I can open the website but can't sign in

Open your actual server's HTTPS address. The project website links to documentation and release files. If sign-ups are closed, ask an administrator for a fresh invite and open the full invite link before trying to sign in.

## The web client loads but live chat disconnects

Check that the reverse proxy forwards WebSocket upgrades to the Accordance service and uses an adequate read timeout. A successful HTTP health check can coexist with a broken WebSocket connection. See the [reverse proxy guide](https://github.com/Zazen9/Accordance/blob/main/docs/REVERSE_PROXY.md).

## Chat works but calls stay connecting

Check that clients can resolve the WebRTC announced hostname and reach the configured media port. The default is `40000` on both TCP and UDP. Publish it directly from the container and forward it through your firewall or router. Test from a second network to distinguish a public forwarding issue from a LAN routing issue.

## I can join a call, but others can't hear me

Check that you're unmuted and the browser can access the selected microphone. If another participant also can't hear or receive screen shares, check the media port steps above.

## The picture works but screen audio is missing

Check the share’s sound control separately from the microphone. For web sharing, choose a separate tab and enable audio in the picker. See [Share sound](docs.html?page=web%2Fbrowser-support.md#share-sound). If a received stream disappears and Accordance offers **Retry**, select it to reconnect the stream while remaining in the call.

## The Claim server form is missing

The form appears after sign-in on an unclaimed Rust server. If an owner already claimed it, ask that owner for access. Check that the web client and server came from the same image if you are testing a new deployment.

## How do I know the container is running?

Check the container logs and request `/healthz` on the server. Then sign in and join a call to verify the WebSocket and media paths. Share only redacted logs when asking for help.
