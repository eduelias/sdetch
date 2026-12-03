# Hardware log

| Date | Phase | Hardware | Image | Result | Notes |
|---|---|---|---|---|---|
| 2026-12-01 | P08, P12, P13 | MacBook Pro (Apple silicon), macOS 26.7; a Compute Module 3 family module (BCM2710 boot ROM, 32 GB eMMC) on a Waveshare carrier board in USB boot mode | a Fedora IoT based image, 7.29 GB raw, MBR with one FAT and two ext4 partitions | passed; not yet booted | `sdetch flash IMAGE --rpiboot --grow`. The module was booted over USB (one file-server request failed with `0xe00002ed` and passed on the retry) and its eMMC appeared as `RPi-MSD- 0001`, 31.27 GB. The last partition was grown from 6.66 GB to 30.64 GB. Touch ID through `authopen` opened the disk. 4.38 GB written in 11m05s (6.6 MB/s), read back and verified in 8m25s (8.7 MB/s), ejected. The image file was unchanged afterwards and no partition copy was left. Booting the module from it is still open. |
| pending | P08 | Mac, SD card or USB stick that may be erased | none | pending | `sdetch list --all` shows the internal disk as refused and the card as accepted |
| pending | P08 | Mac, SD card or USB stick that may be erased | a Raspberry Pi OS Lite image | pending | `sdetch flash IMAGE --disk <card>` asks for Touch ID, writes, verifies and ejects |
| pending | P08 | Raspberry Pi with the card from the previous row | a Raspberry Pi OS Lite image | pending | the card boots a Raspberry Pi |
| pending | P08 | Mac | a Raspberry Pi OS Lite image | pending | `sdetch flash IMAGE --disk disk0` is refused |
| pending | P10 | Raspberry Pi, a current Raspberry Pi OS image | Raspberry Pi OS | pending | flashed with a profile (user, key, Wi-Fi): boots, joins the network, accepts the key; note whether `--preset auto` detected cloud-init |
| pending | P10 | Raspberry Pi, an Ubuntu Server image for Raspberry Pi | Ubuntu Server | pending | the same; note whether `--preset auto` detected cloud-init |
| 2026-12-03 | P09 | MacBook Pro (Apple silicon), macOS 26.7 | none | passed | `sudo helper/install.sh --name-prefix RPi-MSD --max-size 64000000000` showed the limits, asked for `yes` and installed in 12 s. Afterwards `/usr/local/libexec/sdetch-grant` was root:wheel 755, `/etc/sudoers.d/sdetch` root:wheel 440 and `/etc/sdetch-grant.conf` root:wheel 644 with the two limits. It was installed while a flash was running; that flash was unaffected. |
| pending | P09 | Mac, that card reader | any image | pending | `sdetch flash` on that reader writes without a Touch ID prompt |
| 2026-12-03 | P09 | MacBook Pro (Apple silicon), macOS 26.7 | none | passed | `sudo -n /usr/local/libexec/sdetch-grant disk0` ran as root through the sudoers rule with no password prompt and printed `disk0 is refused: System`, exit code 1. This is the helper's first run as root. |
| pending | P09 | Mac, that card reader | none | pending | after unplugging and replugging the reader, `ls -l /dev/rdiskN` shows root as owner |
| pending | P09 | Mac | none | pending | `sudo helper/install.sh` without `--name-prefix` or `--any-disk` refuses and installs nothing |
| pending | P09 | Mac | none | pending | `sudo helper/install.sh --uninstall` removes everything |
| pending | P11 | Raspberry Pi | a Debian or Raspberry Pi OS based image without cloud-init | pending | flashed with keys and Wi-Fi through `--preset rootfs`: boots, joins the network, accepts the key |
| pending | P11 | a board that runs Fedora | a Fedora image with SELinux enforcing | pending | the same; `ausearch -m avc` shows no denial for the four files; record the right label if one is wrong |
| pending | P13 | Compute Module (note CM3, CM3+ or CM4) on a carrier board in USB boot mode | none | pending | `sdetch rpiboot` reports the eMMC as a disk named `RPi-MSD...` |
| pending | P13 | the same Compute Module | any image | pending | `sdetch flash IMAGE --rpiboot` writes and verifies the eMMC (seen on 2026-12-01, first row), and the module boots from it afterwards (still open); note the module type for each run |
| pending | P15 | Raspberry Pi, Raspberry Pi OS Bookworm image | Raspberry Pi OS Bookworm | pending | flashed with a full profile through `--preset rpi-firstrun`: boots, reboots once, has the hostname, user, key and Wi-Fi |
| pending | P15 | the same Raspberry Pi | the same image | pending | after that boot `/boot/firmware/cmdline.txt` has no `systemd.run` and `firstrun.sh` is gone; if either remains, record it (the script uses `/boot/...`, Bookworm mounts the partition at `/boot/firmware`) |
