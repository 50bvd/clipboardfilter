#!/bin/sh
# Installs the package and the tools of its tests on a distribution.
# Usage: scripts/e2e-setup.sh <directory of the packages>
set -eu
packages=$1
. /etc/os-release
echo "Distribution: $PRETTY_NAME"

case "$ID ${ID_LIKE:-}" in
  *debian* | *ubuntu*)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q
    apt-get install -y -q udev # Missing in the images; a real system has it
    # What a user does; its dependencies come with it
    apt-get install -y -q "$packages"/*.deb
    apt-get install -y -q webkit2gtk-driver || apt-get install -y -q webkitgtk-webdriver || true
    apt-get install -y -q xvfb xauth openbox xdotool xclip dbus sway wtype wl-clipboard \
      libglib2.0-bin gnome-settings-daemon-common procps
    ;;
  *fedora*)
    dnf install -y -q "$packages"/*.rpm
    dnf install -y -q /usr/bin/WebKitWebDriver || true
    dnf install -y -q xorg-x11-server-Xvfb openbox xdotool xclip dbus-daemon sway wtype \
      wl-clipboard gnome-settings-daemon procps-ng
    ;;
  *suse*)
    zypper -n -q install --allow-unsigned-rpm "$packages"/*.rpm
    # The image has busybox tools, which conflict with the ones needed
    zypper -n -q install --force-resolution webkitgtk4-minibrowser gawk xvfb-run xauth openbox xdotool xclip dbus-1-daemon sway wtype \
      wl-clipboard gnome-settings-daemon procps
    ;;
  *arch*)
    # No package yet: the program of the .deb, with the libraries it needs
    pacman -Syu --noconfirm --needed -q webkit2gtk-4.1 libayatana-appindicator xorg-server-xvfb openbox xdotool xclip \
      sway wtype wl-clipboard gnome-settings-daemon procps-ng binutils
    work=$(mktemp -d)
    (cd "$work" && ar x "$packages"/*.deb && tar xf data.tar.* && cp -r usr /)
    ;;
  *)
    echo "Unknown distribution" >&2
    exit 1
    ;;
esac

# Not in the PATH everywhere
driver=$(find /usr -name WebKitWebDriver 2> /dev/null | head -n 1)
if [ -n "$driver" ]; then
  ln -sf "$driver" /usr/local/bin/WebKitWebDriver
else
  echo "No WebKitWebDriver: the interface is only opened, not driven"
fi
# A copy has no file capability, which containers refuse to run
cp "$(command -v sway)" /usr/local/bin/sway
