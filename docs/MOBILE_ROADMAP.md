# Mobile Platform Development Roadmap

## Overview

This document outlines the approach for developing mobile and console applications for Accordance.

## Current State

- **Desktop**: Linux (AppImage ready), Windows (in progress), macOS (target)
- **Web**: Fully functional via Dioxus web target
- **Server**: Rust, Docker-ready, serves web client at `/`

## iOS/iPad

### Current Feasibility: Low (without native iOS expertise)

**Why it's challenging:**
1. Apple requires native UI elements for App Store approval
2. WebRTC capture has iOS restrictions
3. Fullscreen screen capture requires system extensions (complex)
4. Signing requires Apple Developer Program ($99/year)

**Potential Approaches:**

#### Option A: WebView Wrapper (MVP)
```
iOS WebView (WKWebView)
  ↓
Dioxus Web App (existing Rust web build)
  ↓
Native media bridge for WebRTC/audio
```
- **Pros**: 60-70% code reuse, faster to ship
- **Cons**: Looks like a web app, limited native features

#### Option B: Native iOS App (Production)
```
Native Swift/iOS UI
  ↓
Rust backend viaFFI
  ↓
WebRTC with VideoToolbox
  ↓
ScreenCaptureKit (macOS 12.3+)
```
- **Pros**: Native experience, App Store ready
- **Cons**: Requires Swift expertise, major development work

**Development Requirements:**
- Actual iOS device (iPhone/iPad)
- Xcode and macOS for development
- Apple Developer Program membership
- Native iOS engineer or willingness to learn Swift

**Estimated Timeline:**
- MVP (WebView): 4-8 weeks
- Native: 3-6 months

## Android

### Current Feasibility: Medium-High

**Advantages:**
- WebView apps are acceptable on Play Store
- WebRTC works well on Android
- Less restrictive than iOS

**Approach:**
```
Android App (Kotlin)
  ├─ WebView for UI (Dioxus web build)
  └─ Native media bridge
      ├─ MediaProjection for screen capture
      └─ AudioRecord for microphone
```

**Development Requirements:**
- Android Studio
- Android device(s) for testing
- Play Store account ($25 one-time fee)

**Estimated Timeline:** 6-12 weeks

## Xbox

### Current Feasibility: Medium

**Options:**

#### Option A: Packaged Desktop App
- Run Windows app on Xbox via Windows 10/11 for Xbox
- Leverage existing Windows build
- Add controller navigation

#### Option B: UWP App
- Native Xbox/Windows Universal app
- More complex but better integration

**Development Requirements:**
- Xbox access (development kit or retail with dev mode)
- Windows SDK
- Microsoft Developer Program

## Recommendation

### Phase 1: Desktop Complete
Focus on:
- Windows desktop release
- macOS desktop release
- Docker server production ready

### Phase 2: Mobile Exploration
After desktop is stable:
1. **Android MVP**: WebView wrapper - lowest friction
2. **Test market**: See if mobile users exist
3. **Native iOS**: If demand justifies the effort

### Phase 3: Console (Later)
- Xbox only if there's user demand
- Consider PlayStation separately (even higher barrier)

## Code Architecture Considerations

Current Rust codebase:
- `crates/app` - Dioxus desktop/web UI
- `crates/accordance-api` - Client/server communication
- `crates/voice-engine` - WebRTC media handling
- `crates/server` - Backend server

For mobile:
- Keep `accordance-api` and `server` as-is (network layer)
- Create mobile-specific UI wrappers
- Share media logic where possible (WebRTC is cross-platform)
