# Muzzy setup guide

Open Muzzy from the Start menu and connect your Windows PCs to the same Wi-Fi or Ethernet network.

## Share a mouse and keyboard

1. Open **Host session** on the main PC and use **Add screen** to create a slot for each additional PC. Drag the cards to arrange them.
2. Select **Start pairing**. On each other PC, open **Join session**, enter the host IP and pairing code, choose its screen number, and select **Connect**.
3. Once the screen is connected, move the pointer past the edge toward it. Press **Ctrl+Alt+F12** to disconnect. If a game locks the pointer, try borderless or windowed mode.

## Stream gameplay to another PC

1. On the gaming PC, open **Streaming**. Enter the streaming PC's IP, select **Test pattern + tone**, and choose **Copy URL**.
2. Add that URL as an SRT input on the streaming PC. In OBS, add a **Media Source**, turn off **Local File**, paste the URL into **Input**, and set **Input Format** to `mpegts`.
3. Select **Start stream**. When the test picture and tone arrive, stop the test and choose **Main display** or **Game window**. Start again, then go live from the streaming PC to your preferred platform.
