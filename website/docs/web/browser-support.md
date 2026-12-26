# Browser features and permissions

Start with a current desktop browser and open the server over HTTPS. Text chat, voice, and screen sharing use different browser features, so a browser that can sign in may still limit capture.

## Microphone

Allow microphone access when you join a call. If the prompt never appears or you previously denied it, use the browser's site permissions to allow access, then rejoin. Check the selected microphone and whether another app is using it.

Open **Settings → Audio** and try **Private microphone test** before joining a call. If the start of each word cuts out, lower the **Noise gate** threshold and test again. If background speech gets through, try the **Speech-aware gate**.

## Screen sharing

Choose **Share screen** in the call and select a tab, window, or screen from the browser picker. The browser and operating system determine which sources are offered. On Linux Wayland, the desktop portal also affects which sources you can choose. If the picker does not open, check the site's permissions and try a desktop browser over HTTPS.

## Share sound

In the browser, choose **Sound → Share tab sound**. Select a separate tab playing the audio and enable tab audio in the browser picker. If you see the picture without sound, check **Unmute share audio**. If the browser never supplied an audio track, stop sharing and select the tab again with audio enabled.

On supported desktop clients, **Share computer sound** can transmit audio from other programs even when sharing a single window. Pause private audio first. Select **No sound** to share only the picture.

Choose **Stop sharing** to end the picture and shared audio while staying in the call. If **Retry stopping share** appears, use it before starting another share.

## Mobile browsers

You can open the web client on mobile. Call behavior and screen capture depend on the browser and operating system, so verify the feature you need on that device.

If chat works but the call stays connecting, check [Troubleshooting](docs.html?page=faq%2Findex.md) for server-side media port checks.
