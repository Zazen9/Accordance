# Accordance Android development APK

This Android 8+ shell runs the client served by your Accordance server inside
Android System WebView. The installed APK follows the web client version on
that server. Use the same HTTPS server address you open on your phone.
The APK reopens the last selected server on launch. Tap **Switch server** above
the web client to select a saved address or add one. Selecting a different
server closes the current view and ends any active call.
Android Back returns through web history to the server picker.

## Packaging

Pushing changes under `apk/` or to the Android workflow on the `android`
branch runs **Package Android APK**. Download the **accordance-android-dev**
artifact from the workflow run, extract it, and install `accordance-debug.apk`.
Each clean CI runner generates a debug signing key. If Android rejects an
update because the signature differs, uninstalling the previous dev APK
clears its local sessions and allows a fresh installation.

For a local build with JDK 17, Gradle 8.9 and the Android SDK, run from the
repository root:

```sh
sdkmanager "platforms;android-35" "build-tools;34.0.0"
gradle --project-dir apk assembleDebug
adb install -r apk/build/outputs/apk/debug/accordance-debug.apk
```

## Feature hurdles

| Feature | What to verify on Android |
| --- | --- |
| Sign-in, chat, uploads | The app loads the selected server over HTTPS. Uploads use the system document picker. Verify a small attachment arrives and can be opened by another client. |
| Voice and incoming shares | These use WebRTC in Android System WebView. Check the microphone permission flow, two-way sound, speaker or Bluetooth routing, and playback of a remote share. |
| Sharing the phone screen or device audio | The APK does not implement the native MediaProjection capture and publishing path. |
| Background calls and notifications | The APK has no foreground call service or native push integration. Background call continuity and alerts with the app closed are outside this first build. |
| Downloads | In-app file downloads do not yet have an Android download handler. |

## Device checks

Open your server, sign in, send a test message, rotate the phone, and return
with Back. Test the microphone with the site's private microphone test and
a second call participant. Check both denial and approval, then leave and
rejoin. Microphone access requires consent for the server origin and the
Android app permission. The shell has no native screen-capture service.
