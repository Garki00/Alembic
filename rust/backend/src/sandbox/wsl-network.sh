# 在接收任何用户命令前校验独立副本，避免检查和执行之间替换宿主路径。
set -eu
test "$(id -u)" -ne 0
umask 077
stage=$(mktemp -d /tmp/alembic-net.XXXXXXXXXXXX)
trap 'rm -f -- "$stage/pasta"; rmdir -- "$stage"' EXIT
cp -- "$1" "$stage/pasta"
printf '%s  %s\n' 2edcf1d787b21564045045f27def85e6397b930557ce5884ed8bfa8d0c77e048 "$stage/pasta" | sha256sum -c --status -
chmod 500 "$stage/pasta"
shift
export ALEMBIC_PARENT_NET=$(readlink /proc/self/ns/net)
# pasta 新建用户和网络命名空间。禁止映射宿主回环及两个方向的端口转发。
"$stage/pasta" -q -f -4 --config-net --no-map-gw --dns-forward 192.0.2.53 -t none -u none -T none -U none -- \
    /usr/bin/unshare -mpfiu --kill-child --mount-proc /bin/sh -ceu "$@"
