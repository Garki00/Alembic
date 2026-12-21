# Fixed bootstrap executed only inside private user, PID, mount, network and IPC namespaces.
set -eu
test "$(id -u)" = 0
test "$$" = 1
test -n "$ALEMBIC_PARENT_NET"
test "$(readlink /proc/self/ns/net)" != "$ALEMBIC_PARENT_NET"
awk 'NR==1 {exit !($1==0 && $2>0 && $3==1)}' /proc/self/uid_map
# 在独立网络命名空间内阻止向私网、链路本地和组播地址路由。降权后命令不能改变规则。
for prefix in 0.0.0.0/8 10.0.0.0/8 100.64.0.0/10 169.254.0.0/16 172.16.0.0/12 192.168.0.0/16 198.18.0.0/15 224.0.0.0/3; do
    /usr/sbin/ip -4 rule add pref 100 to "$prefix" prohibit
done
workspace=$1
test "$(readlink -e -- "$workspace")" = "$workspace"
case "$(findmnt -n -o FSTYPE -T "$workspace")" in 9p|drvfs) ;; *) exit 125;; esac
# 拒绝已有的硬链接及重解析路径，避免通过工作区别名写入外部文件。
alias_path=$(find "$workspace" -xdev \( -type l -o \( -type f -links +1 \) \) -print -quit)
test -z "$alias_path"
mount -in -t tmpfs -o nodev,nosuid,size=32m tmpfs /tmp
cd /tmp
mkdir usr usr/lib dev workspace tmp etc proc
# pasta 仅为此虚拟地址的 UDP 53 转发 DNS，不需要放开宿主 DNS 所在私网。
printf 'nameserver 192.0.2.53\n' >etc/resolv.conf
mkdir -p etc/ssl/certs
cp /etc/ssl/certs/ca-certificates.crt etc/ssl/certs/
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
