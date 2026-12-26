# Accordance audio routing

```mermaid
flowchart LR
    Mic["Selected microphone"] --> DSP["Microphone processing<br/>voice isolation or RNNoise, gate, dynamics"]
    Tone["Automated tests only<br/>synthetic tone"] --> VoiceTX
    DSP --> VoiceTX["Voice track<br/>mic mute"]
    VoiceTX --> SFU["Server forwards separate tracks"]
    Share["Linux program audio<br/>or web tab audio"] --> Filter["Exclude Accordance audio<br/>share mute"]
    Filter --> ShareTX["Screen-audio track"]
    ShareTX --> SFU
    SFU --> RX["Remote voice and share audio"]
    RX --> Gain["Member volume and Commander for voice<br/>share mute and deafen for playback"]
    Gain --> Out["Local output"]
    Clip["Soundboard clip selected"] --> Event["Room event<br/>clip ID, not an audio track"]
    Event --> OtherClip["Each listener plays the clip locally<br/>deafen applies"]
    OtherClip --> Out
    Clip --> Cues["Sender preview and call cues<br/>local playback"]
    Cues --> Out

    classDef mic fill:#cceaff,stroke:#1774a9,color:#0a293a
    classDef share fill:#d8f5df,stroke:#258647,color:#163720
    classDef receive fill:#e4dbff,stroke:#7256b5,color:#26173f
    classDef cues fill:#ffe9bd,stroke:#a66616,color:#442b0e
    class Mic,DSP,VoiceTX,Tone mic
    class Share,Filter,ShareTX share
    class SFU,RX,Gain,Out receive
    class Clip,Event,OtherClip,Cues cues
    linkStyle 0,1,2,3 stroke:#1774a9,stroke-width:2px
    linkStyle 4,5,6 stroke:#258647,stroke-width:2px
    linkStyle 7,8,9 stroke:#7256b5,stroke-width:2px
    linkStyle 10,11,12,13,14 stroke:#a66616,stroke-width:2px
```

Calls use the selected microphone. Automated tests can substitute a synthetic
tone that bypasses microphone processing. The private microphone test plays
back locally and never sends the recording to the call.
The microphone path does not take audio from the call playback mix. Soundboard
clips from other members obey deafen. Your own clip plays once through the local
cue player, including when deafened.

Linux share audio uses individual playback streams. It excludes Accordance's
process, marked cue players, and streams with an unknown owner. Windows native
screen sharing currently sends video without share audio. In browsers, share
audio requires an identifiable external browser tab. The app requests that
the current tab, system audio, and window audio be excluded, then checks the
returned track before attaching its audio. If the capture handle changes to
an Accordance call, it stops the shared audio track.

Physical speaker-to-microphone pickup and OS-level loopback inputs remain
possible. The in-app routing audit cannot verify a machine's mixer, acoustic
setup, or whether its browser exposes capture metadata. Use the live routing
cases in [CHECKLIST.md](../CHECKLIST.md) for those checks.
