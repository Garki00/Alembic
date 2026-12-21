# Fixed bootstrap executed only inside private user, PID, mount, network and IPC namespaces.
set -eu
test "$(id -u)" = 0
test "$$" = 1
awk 'NR==1 {exit !($1==0 && $2>0 && $3==1)}' /proc/self/uid_map
workspace=$1
test "$(readlink -e -- "$workspace")" = "$workspace"
case "$(findmnt -n -o FSTYPE -T "$workspace")" in 9p|drvfs) ;; *) exit 125;; esac
# 拒绝已有的硬链接及重解析路径，避免通过工作区别名写入外部文件。
alias_path=$(find "$workspace" -xdev \( -type l -o \( -type f -links +1 \) \) -print -quit)
test -z "$alias_path"
mount -in -t tmpfs -o nodev,nosuid,size=32m tmpfs /tmp
cd /tmp
mkdir usr usr/lib dev workspace tmp etc proc
for path in usr/bin usr/lib/x86_64-linux-gnu usr/lib64 usr/share usr/lib/git-core; do
    test -d "/$path" || continue
    mkdir -p "$path"
    mount -in --bind "/$path" "$path"
    mount -ino remount,bind,ro,nodev,nosuid "$path"
done
ln -s usr/bin bin
ln -s usr/lib lib
ln -s usr/lib64 lib64
for device in null zero random urandom; do
    touch "dev/$device"
    mount -in --bind "/dev/$device" "dev/$device"
done
mount -in -t tmpfs -o nodev,nosuid,size=256m,mode=1777 tmpfs tmp
mount -in --bind "$workspace" workspace
mount -ino remount,bind,nodev,nosuid,nosymfollow workspace
mount -ino remount,bind,ro,nodev,nosuid /tmp
exec /usr/sbin/chroot /tmp /usr/bin/setpriv --no-new-privs --bounding-set=-all --inh-caps=-all --ambient-caps=-all /usr/bin/env -i HOME=/tmp TMPDIR=/tmp PATH=/usr/bin:/bin LANG=C.UTF-8 /bin/bash --noprofile --norc -c '
    set -eu
    cd -P -- "/workspace/$1"
    case "$PWD/" in /workspace/*) ;; *) exit 125;; esac
    printf "ALEMBIC_READY\n"
    IFS= read -r command
    exec 3<&0
    trap "exit 125" TERM
    ( IFS= read -r _ <&3 || kill -TERM 1 ) &
    /bin/bash --noprofile --norc -c "$command" </dev/null 3<&- &
    wait "$!"
' sandbox "$2"
