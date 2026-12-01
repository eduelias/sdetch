# Hardware log

| Date | Phase | Hardware | Image | Result | Notes |
|---|---|---|---|---|---|
| pending | P08 | Mac, SD card or USB stick that may be erased | none | pending | `sdetch list --all` shows the internal disk as refused and the card as accepted |
| pending | P08 | Mac, SD card or USB stick that may be erased | a Raspberry Pi OS Lite image | pending | `sdetch flash IMAGE --disk <card>` asks for Touch ID, writes, verifies and ejects |
| pending | P08 | Raspberry Pi with the card from the previous row | a Raspberry Pi OS Lite image | pending | the card boots a Raspberry Pi |
| pending | P08 | Mac | a Raspberry Pi OS Lite image | pending | `sdetch flash IMAGE --disk disk0` is refused |
| pending | P10 | Raspberry Pi, a current Raspberry Pi OS image | Raspberry Pi OS | pending | flashed with a profile (user, key, Wi-Fi): boots, joins the network, accepts the key; note whether `--preset auto` detected cloud-init |
| pending | P10 | Raspberry Pi, an Ubuntu Server image for Raspberry Pi | Ubuntu Server | pending | the same; note whether `--preset auto` detected cloud-init |
| pending | P09 | Mac | none | pending | `sudo helper/install.sh --name-prefix <prefix of your card reader>` installs |
| pending | P09 | Mac, that card reader | any image | pending | `sdetch flash` on that reader writes without a Touch ID prompt |
| pending | P09 | Mac | none | pending | `sudo -n /usr/local/libexec/sdetch-grant disk0` is refused |
| pending | P09 | Mac, that card reader | none | pending | after unplugging and replugging the reader, `ls -l /dev/rdiskN` shows root as owner |
| pending | P09 | Mac | none | pending | `sudo helper/install.sh` without `--name-prefix` or `--any-disk` refuses and installs nothing |
| pending | P09 | Mac | none | pending | `sudo helper/install.sh --uninstall` removes everything |
| pending | P11 | Raspberry Pi | a Debian or Raspberry Pi OS based image without cloud-init | pending | flashed with keys and Wi-Fi through `--preset rootfs`: boots, joins the network, accepts the key |
| pending | P11 | a board that runs Fedora | a Fedora image with SELinux enforcing | pending | the same; `ausearch -m avc` shows no denial for the four files; record the right label if one is wrong |
| pending | P13 | Compute Module (note CM3, CM3+ or CM4) on a carrier board in USB boot mode | none | pending | `sdetch rpiboot` reports the eMMC as a disk named `RPi-MSD...` |
| pending | P13 | the same Compute Module | any image | pending | `sdetch flash IMAGE --rpiboot` writes and verifies the eMMC, and the module boots from it afterwards; note the module type for each run |
| pending | P15 | Raspberry Pi, Raspberry Pi OS Bookworm image | Raspberry Pi OS Bookworm | pending | flashed with a full profile through `--preset rpi-firstrun`: boots, reboots once, has the hostname, user, key and Wi-Fi |
| pending | P15 | the same Raspberry Pi | the same image | pending | after that boot `/boot/firmware/cmdline.txt` has no `systemd.run` and `firstrun.sh` is gone; if either remains, record it (the script uses `/boot/...`, Bookworm mounts the partition at `/boot/firmware`) |
