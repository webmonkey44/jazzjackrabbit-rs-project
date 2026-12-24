#!/bin/bash
# The find root for the zig Linux build (tools/package.sh): links to this
# system's X11 / Wayland / ALSA / PulseAudio / ... headers and libraries
# only, so SDL compiles its backends (loaded at run time) while everything
# else comes from zig's glibc 2.17.
I=$HOME/.cache/jazz4sdl/zig-inc; R=$HOME/.cache/jazz4sdl/zig-root
mkdir -p "$I" "$R/usr/lib/x86_64-linux-gnu"
for x in X11 xcb alsa xkbcommon pulse dbus-1.0 GL EGL KHR GLES GLES2 GLES3 libdrm drm gbm.h libudev.h ibus-1.0 libdecor-0 /usr/include/wayland-*.h; do
  x=${x#/usr/include/}; [ -e "/usr/include/$x" ] && ln -sfn "/usr/include/$x" "$I/$x"
done
[ -e /usr/lib/x86_64-linux-gnu/dbus-1.0/include/dbus/dbus-arch-deps.h ] && ln -sfn /usr/lib/x86_64-linux-gnu/dbus-1.0/include/dbus/dbus-arch-deps.h "$I/"
ln -sfn "$I" "$R/usr/include"
for f in /usr/lib/x86_64-linux-gnu/lib{X11,Xext,Xcursor,Xi,Xfixes,Xrandr,Xrender,Xss,Xxf86vm,Xinerama,xkbcommon,wayland-client,wayland-egl,wayland-cursor,decor-0,asound,pulse,pulse-simple,dbus-1,udev,GL,EGL,GLESv2,drm,gbm,ibus-1.0}.so; do
  [ -e "$f" ] && ln -sfn "$f" "$R/usr/lib/x86_64-linux-gnu/"
done
exit 0
