# Archived user-isolated sandbox

This directory keeps the previous Windows command sandbox, which ran each
command as one of two dedicated local users with a per-user firewall and a
loopback CONNECT proxy. It is no longer imported by the runtime and receives no
maintenance.

`windows_local_user.py` is the backend, `proxy.py` the former proxy, and
`config.py` the former network settings store. They stay here for reference
only; do not wire them back without a new security review.
