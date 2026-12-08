# Sourced by ./mma (bash) and install.sh (sh), so POSIX only.

# uses_dev_shell ROOT succeeds when cargo has to come from ROOT's Nix dev shell.
uses_dev_shell() {
  ! command -v cargo >/dev/null 2>&1 \
    && command -v nix >/dev/null 2>&1 \
    && [ -f "$1/flake.nix" ]
}

# with_cargo ROOT COMMAND... runs COMMAND, inside the dev shell when needed.
with_cargo() {
  dev_root="$1"
  shift
  if uses_dev_shell "$dev_root"; then
    set -- nix develop "$dev_root" --command "$@"
  fi
  "$@"
}
