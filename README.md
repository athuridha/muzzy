<p align="center">
  <img src="assets/muzzy.png" width="140" alt="Muzzy emblem">
</p>

<h1 align="center">Muzzy</h1>

<p align="center">
  Play on one PC. Run the stream from another.
</p>

<p align="center">
  <a href="https://github.com/athuridha/muzzy/releases/latest"><strong>Download for Windows x64</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#quick-start">Quick start</a>
</p>

![Muzzy adds a third screen and drags it below the second screen](docs/muzzy-demo.gif)

Muzzy streams gameplay and desktop audio between Windows PCs on the same network. Share a mouse and keyboard across those PCs and move the pointer between them like you would with a multi-monitor setup.

## Features

- **Pair once.** Discover a host on your local network, enter its six-digit PIN, and use the same connection for screen viewing and mouse and keyboard control.
- **Live Monitor.** Watch the primary display of a paired PC when that PC allows screen sharing.
- **Gameplay and audio over SRT.** Capture your main display or a game window and send it over Wi-Fi or Ethernet without a capture card.
- **One mouse and keyboard.** Share control across up to 16 Windows PCs in one session and switch by moving the pointer past a screen edge.
- **Drag-and-drop layout.** Arrange the screens to match their positions on your desk. Muzzy saves the layout for your next session.
- **Built-in test signal.** Verify that video and audio reach your streaming PC before switching to the game.
- **Streaming presets.** Choose 720p30, 720p60, or 1080p60 to suit your network.
- **Updates.** Muzzy checks GitHub Releases on launch. Download and install a verified update from the app when you are ready.

## Install

1. [Download the Windows x64 installer](https://github.com/athuridha/muzzy/releases/latest) and run it on each PC you want to control or use as a capture source. It includes the media engine and installs for your Windows account without administrator access.
2. Open **Muzzy** from the Start menu. Connect your PCs to the same local network.

## Quick start

- **Pair a device.** Open **Devices** on both PCs. Start pairing in **Host session**, then select the discovered host and enter its PIN in **Join session**.
- **Watch or control.** Select **Watch screen** after the host enables screen sharing, or choose a screen number and select **Enable control**. Both actions use the existing pairing.
- **Game streaming.** Set the receiver IP in **Streaming**, start with **Test pattern + tone**, and add the SRT input on your streaming PC. Switch the source to your display or game window once the test signal arrives.

[Read the setup guide](docs/guide.md) for pairing and the OBS example.

## Build

See the [Windows build and packaging guide](docs/build.md).

## Contributor

[@athuridha](https://github.com/athuridha) · Creator and maintainer
