#!/bin/sh
# Install (or with --uninstall remove) the sdetch grant helper, so `sdetch flash` can open a
# disk without a Touch ID prompt on every run.
#
#   cargo build --release -p sdetch-grant
#   sudo helper/install.sh --name-prefix TEXT [--max-size BYTES] [--min-size BYTES] [-y]
#   sudo helper/install.sh --any-disk [--max-size BYTES] [--min-size BYTES] [-y]
#   sudo helper/install.sh --uninstall
#
# It installs root-owned files:
#   /usr/local/libexec/sdetch-grant     the helper (root:wheel 755)
#   /etc/sudoers.d/sdetch               "<you> ALL=(root) NOPASSWD: <helper>" (root:wheel 440)
#   /etc/sdetch-grant.conf              the limits, only when an option sets one (root:wheel 644)

set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH

DEST_DIR=/usr/local/libexec
DEST=$DEST_DIR/sdetch-grant
RULE=/etc/sudoers.d/sdetch
# Under /etc, which is root-owned on every Mac; /usr/local/etc can be user-writable.
CONF_DIR=/etc
CONF=$CONF_DIR/sdetch-grant.conf
# Where earlier versions put it; removed on install and uninstall.
OLD_CONF=/usr/local/etc/sdetch-grant.conf
DEFAULT_MAX=256000000000

die() { echo "install.sh: $*" >&2; exit 1; }
usage() {
    die "usage: sudo $0 (--name-prefix TEXT | --any-disk) [--max-size BYTES] [--min-size BYTES] [-y] | --uninstall"
}

[ "$(id -u)" = 0 ] || die "run it with sudo"

uninstall=no
yes=no
max=
min=
prefix=
any=no
while [ $# -gt 0 ]; do
    case "$1" in
        --uninstall) uninstall=yes ;;
        -y|--yes) yes=yes ;;
        --any-disk) any=yes ;;
        --max-size) [ $# -ge 2 ] || usage; max=$2; shift ;;
        --min-size) [ $# -ge 2 ] || usage; min=$2; shift ;;
        --name-prefix) [ $# -ge 2 ] || usage; prefix=$2; shift ;;
        *) usage ;;
    esac
    shift
done

if [ "$uninstall" = yes ]; then
    rm -f "$RULE" "$DEST" "$CONF" "$OLD_CONF"
    echo "removed $RULE, $DEST and $CONF"
    exit 0
fi

# A name prefix is required, so the helper does not hand over every USB or SD disk.
if [ "$any" = yes ] && [ -n "$prefix" ]; then
    die "--any-disk and --name-prefix cannot be combined"
fi
if [ "$any" != yes ] && [ -z "$prefix" ]; then
    die "without a name prefix the helper would hand over any USB or SD disk up to the size limit, external backup drives included. Either give --name-prefix TEXT (the start of your card reader's name as 'sdetch list' shows it), or --any-disk to accept that. Nothing was installed."
fi

# The same rules as the helper's configuration parser, checked here so a typo stops now.
for v in "$max" "$min"; do
    case "$v" in
        '') ;;
        *[!0-9]*) die "a size is a number of bytes: $v" ;;
        *) [ ${#v} -le 20 ] || die "size too large: $v" ;;
    esac
done
case "$prefix" in
    *[!A-Za-z0-9\ ._-]*) die "a name prefix holds only letters, digits, space, - _ and ." ;;
esac
[ ${#prefix} -le 64 ] || die "a name prefix is at most 64 characters"

user=${SUDO_USER:-}
case "$user" in
    ''|root) die "run it with sudo from your own account, not as root" ;;
    *[!A-Za-z0-9._-]*) die "unexpected user name: $user" ;;
esac

src=$(cd "$(dirname "$0")/.." && pwd)/target/release/sdetch-grant
[ -f "$src" ] || die "$src not found; build it first: cargo build --release -p sdetch-grant"

echo "The grant helper gives $user passwordless raw write access to every disk the policy"
echo "accepts (a whole, writable, physical USB or SD disk with 512-byte sectors that does not"
echo "hold the running system), within these limits:"
echo "  minimum size: ${min:-0} bytes"
echo "  maximum size: ${max:-$DEFAULT_MAX} bytes"
if [ "$any" = yes ]; then
    echo "  name prefix:  (none)"
    echo "With --any-disk, EVERY USB or SD disk the policy accepts can be handed over,"
    echo "external backup drives included."
else
    echo "  name prefix:  $prefix"
fi
if [ "$yes" != yes ]; then
    printf 'Type yes to install: '
    read -r answer || answer=
    [ "$answer" = yes ] || die "not installed"
fi

mkdir -p "$DEST_DIR"
chown root:wheel "$DEST_DIR"
chmod 755 "$DEST_DIR"

# Every directory above the helper must be root-owned and not writable by others, or a user
# could swap the file that sudoers lets run as root.
d=$DEST_DIR
while :; do
    set -- $(stat -f '%u %Lp' "$d")
    [ "$1" = 0 ] || die "$d is not owned by root"
    case "$2" in
        *[2367]?|*?[2367]) die "$d is writable by group or others (mode $2)" ;;
    esac
    [ "$d" = / ] && break
    d=$(dirname "$d")
done

# The limits first, so the rule never lets the helper run with fewer of them than asked for.
rm -f "$OLD_CONF"
if [ -n "$max$min$prefix" ]; then
    ctmp=$(mktemp "$CONF_DIR/.sdetch-grant.conf.XXXXXX")
    {
        echo "# Written by helper/install.sh; read by $DEST."
        [ -z "$min" ] || echo "min_size=$min"
        [ -z "$max" ] || echo "max_size=$max"
        [ -z "$prefix" ] || echo "name_prefix=$prefix"
    } > "$ctmp"
    chown root:wheel "$ctmp"
    chmod 644 "$ctmp"
    mv -f "$ctmp" "$CONF"
else
    rm -f "$CONF"
fi

tmp=$(mktemp "$DEST_DIR/.sdetch-grant.XXXXXX")
cp "$src" "$tmp"
chown root:wheel "$tmp"
chmod 755 "$tmp"
mv -f "$tmp" "$DEST"

rtmp=$(mktemp -t sdetch-sudoers)
printf '%s ALL=(root) NOPASSWD: %s\n' "$user" "$DEST" > "$rtmp"
visudo -cf "$rtmp" >/dev/null || { rm -f "$rtmp"; die "visudo rejected the rule"; }
chown root:wheel "$rtmp"
chmod 440 "$rtmp"
mv -f "$rtmp" "$RULE"

echo "installed $DEST and $RULE (for $user)"
[ -n "$max$min$prefix" ] && echo "limits in $CONF"
exit 0
