# A Fedora desktop's parts, for on-fedora.sh: systemd with a signed-in user, virtual displays, a
# software Vulkan driver and FUSE. No Midna, and nothing only a build needs.
FROM registry.fedoraproject.org/fedora:latest
RUN dnf install -y -q systemd dbus-daemon sudo procps-ng util-linux findutils which jq python3 \
      curl openssl desktop-file-utils fuse3 mesa-vulkan-drivers vulkan-loader fontconfig \
      xorg-x11-server-Xvfb openbox xdotool ImageMagick sway grim \
      libxkbcommon libxkbcommon-x11 libxcb libwayland-client dejavu-sans-fonts dejavu-sans-mono-fonts google-noto-color-emoji-fonts \
    && dnf clean all
ARG UID=1000
RUN useradd --create-home --uid "$UID" tester && echo 'tester ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/tester
CMD ["/sbin/init"]
