#!/usr/bin/env bash
# Starts an SSH server of its own, as the user who runs this, for the test
# of SFTP against a real server (ffss-core/tests/sftp_live.rs). Nothing of
# the user's is used or changed: the server, its key, the key it takes and
# the home the test signs in from are all in the folder given.
#
#   eval "$(tools/sftp-server.sh /tmp/ffss-sftp)"
#   ./coverage.sh          # runs the live test too, now that FFSS_SFTP is set
#
# It prints what to set for the test: FFSS_SFTP, the folder on the
# server, FFSS_SFTP_HOME, the home the test runs in, where it finds the
# key and the name of the server, and FFSS_SFTP_PASSPHRASE, the
# passphrase the key is locked with. The server listens on 127.0.0.1:2222 (or $FFSS_SFTP_PORT) until it is stopped with
# `kill "$(cat <folder>/sshd.pid)"`.
set -euo pipefail

dir=${1:?the folder to keep the server in}
port=${FFSS_SFTP_PORT:-2222}
sshd=$(command -v sshd || echo /usr/sbin/sshd)
sftp=$(for f in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server \
  /usr/libexec/sftp-server /usr/lib/ssh/sftp-server; do
  [ -x "$f" ] && echo "$f" && break
done)
[ -x "$sshd" ] && [ -n "$sftp" ] || {
  echo "Needs sshd and sftp-server (on Ubuntu: apt-get install openssh-server)" >&2
  exit 1
}

mkdir -p "$dir/home/.ssh" "$dir/files"
dir=$(cd "$dir" && pwd)
user=$(id -un)
ssh-keygen -q -t ed25519 -N '' -f "$dir/host_key" <<<y >/dev/null
# The key the test signs in with is locked, so that the passphrase is
# asked for and given too.
passphrase=ffss-test
ssh-keygen -q -t ed25519 -N "$passphrase" -f "$dir/home/.ssh/id_ed25519" <<<y >/dev/null
cp "$dir/home/.ssh/id_ed25519.pub" "$dir/authorized_keys"
chmod 700 "$dir/home/.ssh"
chmod 600 "$dir/authorized_keys"

cat >"$dir/sshd_config" <<EOF
ListenAddress 127.0.0.1
Port $port
HostKey $dir/host_key
PidFile $dir/sshd.pid
AuthorizedKeysFile $dir/authorized_keys
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
PermitRootLogin yes
StrictModes no
UsePAM no
Subsystem sftp $sftp
EOF

# The name the test reaches the server by.
cat >"$dir/home/.ssh/config" <<EOF
Host ffss-test
    HostName 127.0.0.1
    Port $port
    User $user
    IdentityFile $dir/home/.ssh/id_ed25519
EOF

# Run by root, sshd wants a folder to drop its privileges in.
if [ "$(id -u)" = 0 ]; then mkdir -p /run/sshd; fi
"$sshd" -f "$dir/sshd_config" -E "$dir/sshd.log"
for _ in $(seq 50); do
  [ -s "$dir/sshd.pid" ] && break
  sleep 0.1
done
[ -s "$dir/sshd.pid" ] || {
  cat "$dir/sshd.log" >&2
  exit 1
}

echo "export FFSS_SFTP_HOME='$dir/home'"
echo "export FFSS_SFTP='sftp://$user@ffss-test$dir/files'"
echo "export FFSS_SFTP_PASSPHRASE='$passphrase'"
