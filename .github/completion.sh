#!/bin/sh
# Check that bash, zsh and fish complete the command as an installed package set it up:
# nothing here names the completion files. `packages.sh` runs it in the containers.
set -eu

expect() {
  if ! printf '%s\n' "$2" | grep -q -e '--completions'; then
    echo "$1 does not complete demangler:" >&2
    printf '%s\n' "$2" >&2
    exit 1
  fi
  echo "$1 completes demangler"
}

# What bash-completion does at the first Tab; its loader has had two names.
# shellcheck disable=SC2016 # For bash.
expect bash "$(bash --norc -c '
  . /usr/share/bash-completion/bash_completion
  if declare -F _comp_load >/dev/null; then _comp_load demangler; else _completion_loader demangler; fi
  spec="$(complete -p demangler)"
  [[ $spec =~ -F\ ([^ ]+) ]]
  COMP_WORDS=(demangler --comp) COMP_CWORD=1
  "${BASH_REMATCH[1]}" demangler --comp demangler
  printf "%s\n" "${COMPREPLY[@]}"
' 2>&1)"

expect fish "$(fish -c 'complete -C "demangler --comp"' 2>&1)"

# zsh completes only at a prompt: press Tab in a terminal of its own.
# shellcheck disable=SC2016 # For zsh.
expect zsh "$(zsh -f -c '
  zmodload zsh/zpty
  zpty prompt zsh -f -i
  zpty -w prompt "autoload -Uz compinit; compinit -u -D; print re""ady"
  zpty -r -m prompt line "*ready*"
  zpty -w -n prompt $'"'"'demangler --comp\t'"'"'
  for _ in {1..50}; do
    while zpty -r -t prompt line; do text+=$line; done
    [[ $text == *--completions* ]] && break
    sleep 0.1
  done
  print -r -- $text
' 2>&1)"
