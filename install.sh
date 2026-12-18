#!/bin/sh
set -eu
umask 077

install_pctl() (
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) platform=linux-amd64 ;;
        Darwin-arm64) platform=darwin-arm64 ;;
        *) echo "only Linux amd64 and macOS arm64 are supported" >&2; exit 1 ;;
    esac
    bin="$HOME/.local/bin"
    mkdir -p "$bin" "$HOME/.config/pctl"
    if [ -d "$bin/pctl" ] || [ -d "$bin/mihomo" ]; then
        echo "the install path is occupied by a directory" >&2
        exit 1
    fi
    tmp=$(mktemp -d "$bin/.pctl.XXXXXXXX")
    trap 'rm -f "$tmp/$asset" "$tmp/SHA256SUMS"; rmdir "$tmp"' EXIT
    asset="pctl-$platform"
    base=https://github.com/nowhere-man/pctl/releases/latest/download
    curl -q -fsSL --proto '=https' --retry 3 "$base/$asset" -o "$tmp/$asset"
    curl -q -fsSL --proto '=https' --retry 3 "$base/SHA256SUMS" -o "$tmp/SHA256SUMS"
    expected=$(awk -v name="$asset" '$2==name {print $1}' "$tmp/SHA256SUMS")
    if command -v sha256sum >/dev/null; then
        hash=$(sha256sum "$tmp/$asset")
    else
        hash=$(shasum -a 256 "$tmp/$asset")
    fi
    if [ -z "$expected" ] || [ "$expected" != "${hash%% *}" ]; then
        echo "pctl SHA-256 checksum mismatch" >&2
        exit 1
    fi
    chmod 755 "$tmp/$asset"
    "$tmp/$asset" version
    "$tmp/$asset" core install
    mv -f "$tmp/$asset" "$bin/pctl"

    case "${SHELL:-}" in
        */zsh) rc="${ZDOTDIR:-$HOME}/.zshrc" ;;
        *) rc="$HOME/.bashrc" ;;
    esac
    cat > "$HOME/.config/pctl/shell.sh" <<'SHELL_INIT'
case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) export PATH="$HOME/.local/bin:$PATH" ;;
esac
pctl() {
    case "$*" in
        on)
            export http_proxy=http://127.0.0.1:7890 https_proxy=http://127.0.0.1:7890
            export no_proxy=localhost,127.0.0.1,::1,.ts.net,100.64.0.0/10,fd7a:115c:a1e0::/48
            ;;
        off) unset http_proxy https_proxy no_proxy ;;
        *) command pctl "$@" ;;
    esac
}
SHELL_INIT
    line='[ ! -r "$HOME/.config/pctl/shell.sh" ] || . "$HOME/.config/pctl/shell.sh"'
    if ! grep -Fqx "$line" "$rc" 2>/dev/null; then
        printf '\n%s\n' "$line" >> "$rc"
    fi
    printf 'Installed. Reopen your terminal, then run pctl sub add and pctl start.\n'
)
install_pctl
