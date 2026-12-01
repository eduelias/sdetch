# Security

sdetch overwrites disks and ships a helper that runs as root, so reports are welcome.

## Reporting

Use GitHub's private reporting: the "Report a vulnerability" button under the repository's
Security tab. Please do not open a public issue for something exploitable.

## What counts

- A way to get a disk written that the policy should refuse (internal, system, virtual,
  read-only, over the size limit), or a different disk than the one shown.
- Anything that lets the grant helper hand over a disk outside its configured limits, or do
  something other than hand over a disk.
- A profile, image or file name that makes sdetch run a command, or write outside the target.
- An image that makes sdetch report success while the target does not hold the image.

## Status

The project is a pre-release and has not run on real hardware (see
[docs/hardware-log.md](docs/hardware-log.md)). There are no supported versions yet; fixes go
to `main`.
