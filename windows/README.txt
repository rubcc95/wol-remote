WAKE PC REMOTELY: RASPBERRY PI SETUP
=====================================

Requirements:
 - This USB drive and a Windows PC with an SD card reader.
 - An 8 GB (or larger) SD card. IT WILL BE COMPLETELY ERASED.
 - The Raspberry Pi, its power supply, and an Ethernet cable.


1. COPY THE FOLDER
   Copy this folder from the USB drive to your Desktop and unplug the USB.
   This prevents accidentally wiping the USB in step 3.


2. TEST WAKE-ON-LAN ON THE LAN
   a) Connect the Windows PC to the same router as the target PC (Ethernet preferred).
   b) Shut down the target PC normally, keeping it plugged in to power.
   c) Wait 30 seconds and double-click "test-wol.cmd".

   If the PC boots, continue to step 3.
   If not, check the BIOS/UEFI settings ("Wake on LAN" or "Power On By PCI-E",
   and disable "ErP").


3. FLASH THE SD CARD
   a) Insert the SD card into the Windows PC.
   b) Open "rufus-4.16p.exe" and accept the administrator prompt.
      If it is incompatible, use "rufus-4.16_x86p.exe".
   c) Under "Device", select the SD card and verify its size.
   d) Click "SELECT" and choose "wol-pi.img.xz". Do not extract it first.
   e) Click "START" and accept the erase warning.
   f) When the bar says "READY", close Rufus.
   g) If Windows asks to format the card, click NO.
   h) Eject and remove the SD card.


4. BOOT THE RASPBERRY PI
   a) With the Pi unplugged, insert the SD card.
   b) Connect the Ethernet cable from the Pi to the router.
   c) Plug in power.
   d) Wait. First boot takes several minutes. Do not unplug it.


5. VERIFY
   Open the web app on your phone. Once it shows "Listening", it is ready.
   Shut down the PC, turn off Wi-Fi on your phone, and tap "Wake".


CLEANUP
   Delete this folder from your Desktop and USB drive: the image contains
   the read-only polling key for the Raspberry Pi.
