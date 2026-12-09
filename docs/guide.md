# Muzzy setup guide

Open Muzzy from the Start menu and connect your Windows PCs to the same Wi-Fi or Ethernet network.

## Pair two PCs

1. On the main PC, open **Devices**, choose **Host session**, and select **Start pairing**.
2. On the other PC, open **Devices → Join session**. Select the discovered host or enter its current **Host IP**, then enter the six-digit PIN and select **Connect**.
3. The PIN expires after two minutes or one successful connection. Use **New PIN** on the host to connect another PC.

If pairing times out, verify that the host shows **Session active** and copy the IP for the shared Wi-Fi or Ethernet network. If Windows prompts for network access, allow Muzzy on your trusted private network. Device pairing uses TCP and UDP 9864.

## Watch a paired PC

1. On the host, open **Live Monitor** and select **Allow screen sharing**.
2. On the paired PC, select **Watch screen** from **Devices** or **Live Monitor**. Use **Fullscreen** for a larger preview.
3. Select **Stop watching** to leave the preview or **Stop sharing** on the host to stop the picture for all viewers. To end your pairing from the viewer, use **Disconnect device**.

The preview is view-only and has no audio. It supports one viewer and one primary display at up to 720p30. Video preview uses TCP 9863.

### Try Live Monitor through a relay

Use a test build with your own [Muzzy relay](build.md#host-a-relay). Set `MUZZY_RELAY` to the same relay hostname on both PCs before starting Muzzy.

1. Start pairing on the host. Select **Copy invitation** once its relay is ready and send the invitation privately to the viewer. It contains the one-time PIN.
2. On the viewer, paste it into **PIN or invitation** in **Join session** and select **Connect**. Muzzy tries the local address from the invitation first when present.
3. On the host, select **Allow screen sharing**. On the viewer, select **Watch screen**. The status shows whether the preview uses LAN or the relay.

The relay carries encrypted Live Monitor sessions when the local path is blocked. Cursor control and SRT streaming use their existing network paths.

## Share a mouse and keyboard

1. In the host's **Devices** tab, add slots as needed and drag the cards to arrange them.
2. On a paired PC, choose an available screen number and select **Enable control**.
3. Once the screen is connected, move the pointer past the edge toward it. Press **Ctrl+Alt+F12** to stop control. If a game locks the pointer, try borderless or windowed mode. Control uses TCP 9861.

## Stream gameplay to another PC

1. On the gaming PC, open **Streaming**. Enter the streaming PC's IP, select **Test pattern + tone**, and choose **Copy URL**.
2. Add that URL as an SRT input on the streaming PC. In OBS, add a **Media Source**, turn off **Local File**, paste the URL into **Input**, and set **Input Format** to `mpegts`.
3. Select **Start stream**. When the test picture and tone arrive, stop the test and choose **Main display** or **Game window**. Start again, then go live from the streaming PC to your preferred platform.

## Update Muzzy

Muzzy checks GitHub Releases when it opens. You can also select **Check for updates** in the **muzzy** menu. Use **Download update**, then select **Install update** when no session is active.
