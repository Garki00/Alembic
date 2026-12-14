# tools/sandbox/windows_acl.py
"""Windows write-restricted command sandbox.

Commands run under a restricted token whose restricting SIDs carry two
capabilities: the workspace identity and a per-spawn private temp identity.
The token is also lowered to Low integrity, so writes outside the granted
roots are refused even where the user's normal SID would allow them. Every
grant writes an allow ACE for the capability SID, denies child deletion to
everyone, and labels the root Low; any Win32 failure aborts before a process
is created. Reads and network access are intentionally not restricted.
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import hashlib
import logging
import os
import shutil
import struct
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Mapping

from tools.sandbox.base import (
    SandboxError,
    SandboxPolicy,
    SandboxProcess,
    SandboxStatus,
    sandbox_unavailable,
)
from tools.winjob import WindowsJob

_IS_WINDOWS = os.name == "nt"
logger = logging.getLogger(__name__)

_CREATE_UNICODE_ENVIRONMENT = 0x00000400
_CREATE_NO_WINDOW = 0x08000000
_CREATE_SUSPENDED = 0x00000004
_STARTF_USESTDHANDLES = 0x00000100
_WAIT_TIMEOUT = 0x00000102
_TOKEN_QUERY = 0x0008
_TOKEN_DUPLICATE = 0x0002
_TOKEN_ASSIGN_PRIMARY = 0x0001
_TOKEN_ADJUST_DEFAULT = 0x0080
_WRITE_RESTRICTED = 0x00000008
_TOKEN_INTEGRITY_LEVEL = 25
_TOKEN_GROUPS = 2
_TOKEN_DEFAULT_DACL_INFO = 6
_FILE_ALL_ACCESS = 0x001F01FF
_SE_GROUP_LOGON_ID = 0xC0000000
_SE_FILE_OBJECT = 1
_DACL_SECURITY_INFORMATION = 0x00000004
_LABEL_SECURITY_INFORMATION = 0x00000010
_GRANT_ACCESS = 1
_DENY_ACCESS = 3
_TRUSTEE_IS_SID = 0
_TRUSTEE_IS_UNKNOWN = 0
_CONTAINER_INHERIT_ACE = 0x2
_OBJECT_INHERIT_ACE = 0x1
_SUB_CONTAINERS_AND_OBJECTS_INHERIT = 0x3
_FILE_GENERIC_WRITE = 0x120116
_FILE_GENERIC_READ = 0x120089
_FILE_GENERIC_EXECUTE = 0x1200A0
_DELETE = 0x00010000
_FILE_DELETE_CHILD = 0x00000040
_WRITE_OWNER = 0x00080000
_SE_GROUP_INTEGRITY = 0x00000020
_ACL_REVISION = 2
_SYSTEM_MANDATORY_LABEL_ACE_TYPE = 17
_LOW_INTEGRITY_SID = "S-1-16-4096"
_EVERYONE_SID = "S-1-1-0"
_STILL_ACTIVE = 259

if _IS_WINDOWS:
    _kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    _advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)

    class _STARTUPINFO(ctypes.Structure):
        _fields_ = [
            ("cb", wt.DWORD),
            ("lpReserved", wt.LPWSTR),
            ("lpDesktop", wt.LPWSTR),
            ("lpTitle", wt.LPWSTR),
            ("dwX", wt.DWORD),
            ("dwY", wt.DWORD),
            ("dwXSize", wt.DWORD),
            ("dwYSize", wt.DWORD),
            ("dwXCountChars", wt.DWORD),
            ("dwYCountChars", wt.DWORD),
            ("dwFillAttribute", wt.DWORD),
            ("dwFlags", wt.DWORD),
            ("wShowWindow", wt.WORD),
            ("cbReserved2", wt.WORD),
            ("lpReserved2", ctypes.c_void_p),
            ("hStdInput", wt.HANDLE),
            ("hStdOutput", wt.HANDLE),
            ("hStdError", wt.HANDLE),
        ]

    class _PROCESS_INFORMATION(ctypes.Structure):
        _fields_ = [
            ("hProcess", wt.HANDLE),
            ("hThread", wt.HANDLE),
            ("dwProcessId", wt.DWORD),
            ("dwThreadId", wt.DWORD),
        ]

    class _SECURITY_ATTRIBUTES(ctypes.Structure):
        _fields_ = [
            ("nLength", wt.DWORD),
            ("lpSecurityDescriptor", ctypes.c_void_p),
            ("bInheritHandle", wt.BOOL),
        ]

    class _SID_AND_ATTRIBUTES(ctypes.Structure):
        _fields_ = [("Sid", ctypes.c_void_p), ("Attributes", wt.DWORD)]

    class _TOKEN_MANDATORY_LABEL(ctypes.Structure):
        _fields_ = [("Label", _SID_AND_ATTRIBUTES)]

    class _TOKEN_DEFAULT_DACL(ctypes.Structure):
        _fields_ = [("DefaultDacl", ctypes.c_void_p)]

    class _TRUSTEE_W(ctypes.Structure):
        _fields_ = [
            ("pMultipleTrustee", ctypes.c_void_p),
            ("MultipleTrusteeOperation", ctypes.c_int),
            ("TrusteeForm", ctypes.c_int),
            ("TrusteeType", ctypes.c_int),
            ("ptstrName", ctypes.c_void_p),
        ]

    class _EXPLICIT_ACCESS_W(ctypes.Structure):
        _fields_ = [
            ("grfAccessPermissions", wt.DWORD),
            ("grfAccessMode", ctypes.c_int),
            ("grfInheritance", wt.DWORD),
            ("Trustee", _TRUSTEE_W),
        ]

    _kernel32.GetCurrentProcess.restype = wt.HANDLE
    _advapi32.OpenProcessToken.argtypes = [wt.HANDLE, wt.DWORD, ctypes.POINTER(wt.HANDLE)]
    _advapi32.OpenProcessToken.restype = wt.BOOL
    _advapi32.GetTokenInformation.argtypes = [
        wt.HANDLE, ctypes.c_int, ctypes.c_void_p, wt.DWORD, ctypes.POINTER(wt.DWORD),
    ]
    _advapi32.GetTokenInformation.restype = wt.BOOL
    _advapi32.CreateRestrictedToken.argtypes = [
        wt.HANDLE, wt.DWORD, wt.DWORD, ctypes.c_void_p, wt.DWORD, ctypes.c_void_p,
        wt.DWORD, ctypes.c_void_p, ctypes.POINTER(wt.HANDLE),
    ]
    _advapi32.CreateRestrictedToken.restype = wt.BOOL
    _advapi32.CreateProcessAsUserW.argtypes = [
        wt.HANDLE, wt.LPCWSTR, wt.LPWSTR, ctypes.c_void_p, ctypes.c_void_p,
        wt.BOOL, wt.DWORD, ctypes.c_void_p, wt.LPCWSTR,
        ctypes.POINTER(_STARTUPINFO), ctypes.POINTER(_PROCESS_INFORMATION),
    ]
    _advapi32.CreateProcessAsUserW.restype = wt.BOOL
    _kernel32.CreatePipe.argtypes = [
        ctypes.POINTER(wt.HANDLE), ctypes.POINTER(wt.HANDLE),
        ctypes.POINTER(_SECURITY_ATTRIBUTES), wt.DWORD,
    ]
    _kernel32.CreatePipe.restype = wt.BOOL
    _kernel32.SetHandleInformation.argtypes = [wt.HANDLE, wt.DWORD, wt.DWORD]
    _kernel32.SetHandleInformation.restype = wt.BOOL
    _kernel32.CloseHandle.argtypes = [wt.HANDLE]
    _kernel32.CloseHandle.restype = wt.BOOL
    _kernel32.WaitForSingleObject.argtypes = [wt.HANDLE, wt.DWORD]
    _kernel32.WaitForSingleObject.restype = wt.DWORD
    _kernel32.GetExitCodeProcess.argtypes = [wt.HANDLE, ctypes.POINTER(wt.DWORD)]
    _kernel32.GetExitCodeProcess.restype = wt.BOOL
    _kernel32.TerminateProcess.argtypes = [wt.HANDLE, wt.UINT]
    _kernel32.TerminateProcess.restype = wt.BOOL
    _kernel32.ResumeThread.argtypes = [wt.HANDLE]
    _kernel32.ResumeThread.restype = wt.DWORD
    _kernel32.CreateFileW.argtypes = [
        wt.LPCWSTR, wt.DWORD, wt.DWORD, ctypes.c_void_p, wt.DWORD, wt.DWORD, wt.HANDLE,
    ]
    _kernel32.CreateFileW.restype = wt.HANDLE
    _kernel32.LocalFree.argtypes = [ctypes.c_void_p]
    _kernel32.LocalFree.restype = ctypes.c_void_p
    _advapi32.GetLengthSid.argtypes = [ctypes.c_void_p]
    _advapi32.GetLengthSid.restype = wt.DWORD

    _advapi32.ConvertStringSidToSidW.argtypes = [wt.LPCWSTR, ctypes.POINTER(ctypes.c_void_p)]
    _advapi32.ConvertStringSidToSidW.restype = wt.BOOL
    _advapi32.SetEntriesInAclW.argtypes = [
        wt.DWORD, ctypes.POINTER(_EXPLICIT_ACCESS_W), ctypes.c_void_p,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    _advapi32.SetEntriesInAclW.restype = wt.DWORD
    _advapi32.GetNamedSecurityInfoW.argtypes = [
        wt.LPCWSTR, ctypes.c_int, wt.DWORD, ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_void_p),
    ]
    _advapi32.GetNamedSecurityInfoW.restype = wt.DWORD
    _advapi32.SetNamedSecurityInfoW.argtypes = [
        wt.LPWSTR, ctypes.c_int, wt.DWORD, ctypes.c_void_p, ctypes.c_void_p,
        ctypes.c_void_p, ctypes.c_void_p,
    ]
    _advapi32.SetNamedSecurityInfoW.restype = wt.DWORD
    _advapi32.InitializeAcl.argtypes = [ctypes.c_void_p, wt.DWORD, wt.DWORD]
    _advapi32.InitializeAcl.restype = wt.BOOL
    _advapi32.AddMandatoryAce.argtypes = [
        ctypes.c_void_p, wt.DWORD, wt.DWORD, wt.DWORD, ctypes.c_void_p,
    ]
    _advapi32.AddMandatoryAce.restype = wt.BOOL
    _advapi32.SetTokenInformation.argtypes = [
        wt.HANDLE, ctypes.c_int, ctypes.c_void_p, wt.DWORD,
    ]
    _advapi32.SetTokenInformation.restype = wt.BOOL


def _raise_win32(code: str, message: str, *, hint: str = "") -> None:
    error = ctypes.get_last_error()
    detail = ctypes.FormatError(error).strip() if error else ""
    suffix = f" ({detail}, Win32 {error})" if detail else ""
    raise SandboxError(code, f"{message}{suffix}", hint=hint)


_NESTED_TOKEN_DETAIL = (
    "当前进程已运行在受限令牌中（例如从沙盒终端启动），"
    "无法再创建嵌套沙盒；请从普通桌面或终端重新启动 Alembic。"
)


def _current_token_is_restricted() -> bool:
    """Return whether this process already runs under a restricted/sandbox token.

    ``IsTokenRestricted`` is not sufficient here: sandbox tokens created by other
    hosts can carry restricting SIDs while that API still reports false, so read
    ``TokenIsRestricted`` / ``TokenIsSandboxed`` from the token itself.
    """
    token = wt.HANDLE()
    if not _advapi32.OpenProcessToken(
        _kernel32.GetCurrentProcess(), _TOKEN_QUERY, ctypes.byref(token)
    ):
        return False
    try:
        for information_class in (40, 47):  # TokenIsRestricted, TokenIsSandboxed
            size = wt.DWORD(0)
            _advapi32.GetTokenInformation(
                token, information_class, None, 0, ctypes.byref(size)
            )
            if not size.value:
                continue
            buffer = ctypes.create_string_buffer(size.value)
            if not _advapi32.GetTokenInformation(
                token,
                information_class,
                buffer,
                size,
                ctypes.byref(size),
            ):
                continue
            if ctypes.cast(buffer, ctypes.POINTER(wt.DWORD))[0]:
                return True
        return False
    finally:
        _kernel32.CloseHandle(token)


def _probe_failure(restricted: bool, detail: str) -> tuple[str, str]:
    """Choose the status detail and reason code for a failed token probe."""
    if restricted:
        return _NESTED_TOKEN_DETAIL, "sandbox_nested_token"
    return detail, "sandbox_token_unavailable"


def _sid_bytes_from_string(value: str) -> tuple[bytes, ctypes.Array]:
    pointer = ctypes.c_void_p()
    if not _advapi32.ConvertStringSidToSidW(value, ctypes.byref(pointer)):
        _raise_win32("sandbox_sid_failed", f"Could not build SID {value}.")
    try:
        length = int(_advapi32.GetLengthSid(pointer))
        data = ctypes.string_at(pointer, length)
    finally:
        _kernel32.LocalFree(pointer)
    buffer = ctypes.create_string_buffer(data, len(data))
    return data, buffer


def _sid_bytes_from_parts(authority: int, subauthorities: list[int]) -> bytes:
    revision = 1
    count = len(subauthorities)
    header = bytes([revision, count]) + authority.to_bytes(6, "big")
    body = b"".join(int(item).to_bytes(4, "little") for item in subauthorities)
    return header + body


def _capability_sid(digest: bytes) -> str:
    from tools.execution_core import guarded

    parts = list(struct.unpack("<IIII", digest[:16]))
    parts[3] = parts[3] or 1
    expected = "S-1-5-21-" + "-".join(str(item) for item in parts)
    sid = guarded("sid", list(digest[:16]), expected, None)
    if sid is None:
        raise SandboxError("sandbox_sid_failed", "Cannot verify sandbox capability SID.")
    return sid


def workspace_write_sid(workspace: str | Path) -> str:
    """Return the deterministic capability SID for one canonical workspace path."""
    canonical = os.path.normcase(os.path.realpath(str(workspace)))
    digest = hashlib.sha256(canonical.encode("utf-8", "surrogatepass")).digest()
    return _capability_sid(digest)


def temp_write_sid(path: str | Path) -> str:
    """Return the deterministic capability SID for one private temp directory."""
    canonical = os.path.normcase(os.path.realpath(str(path)))
    seed = hashlib.sha256(f"temp:{canonical}".encode("utf-8", "surrogatepass")).digest()
    return _capability_sid(seed)


def _user_sid_bytes() -> bytes:
    token = wt.HANDLE()
    if not _advapi32.OpenProcessToken(_kernel32.GetCurrentProcess(), _TOKEN_QUERY, ctypes.byref(token)):
        _raise_win32("sandbox_token_failed", "Could not open the current process token.")
    try:
        size = wt.DWORD(0)
        _advapi32.GetTokenInformation(token, 1, None, 0, ctypes.byref(size))  # TokenUser
        buffer = ctypes.create_string_buffer(size.value)
        if not _advapi32.GetTokenInformation(token, 1, buffer, size, ctypes.byref(size)):
            _raise_win32("sandbox_token_failed", "Could not read the current user SID.")
        sid_pointer = ctypes.c_void_p.from_buffer(buffer).value
        length = int(_advapi32.GetLengthSid(sid_pointer))
        return ctypes.string_at(sid_pointer, length)
    finally:
        _kernel32.CloseHandle(token)


def _logon_sid_bytes() -> bytes | None:
    """Return the current token's logon SID, which the desktop DACL keys on."""
    token = wt.HANDLE()
    if not _advapi32.OpenProcessToken(
        _kernel32.GetCurrentProcess(), _TOKEN_QUERY, ctypes.byref(token)
    ):
        return None
    try:
        size = wt.DWORD(0)
        _advapi32.GetTokenInformation(token, _TOKEN_GROUPS, None, 0, ctypes.byref(size))
        if size.value == 0:
            return None
        buffer = ctypes.create_string_buffer(size.value)
        if not _advapi32.GetTokenInformation(
            token, _TOKEN_GROUPS, buffer, size, ctypes.byref(size)
        ):
            return None
        count = ctypes.cast(buffer, ctypes.POINTER(wt.DWORD))[0]
        entry_size = ctypes.sizeof(_SID_AND_ATTRIBUTES)
        base = ctypes.addressof(buffer) + 8
        for index in range(count):
            entry = base + index * entry_size
            sid_pointer = ctypes.cast(entry, ctypes.POINTER(ctypes.c_void_p))[0]
            attributes = ctypes.cast(entry + ctypes.sizeof(ctypes.c_void_p), ctypes.POINTER(wt.DWORD))[0]
            if attributes & _SE_GROUP_LOGON_ID and sid_pointer:
                length = int(_advapi32.GetLengthSid(ctypes.c_void_p(sid_pointer)))
                return ctypes.string_at(sid_pointer, length)
        return None
    finally:
        _kernel32.CloseHandle(token)


def _set_token_default_dacl(token: wt.HANDLE, sids: list[bytes]) -> None:
    """Grant the restricting SIDs full access in the token's default DACL.

    A restricted token also applies its restricting SIDs to objects the child
    creates; without this the child cannot open its own events and ALPC ports
    and DLL initialization fails with 0xC0000142.
    """
    size = wt.DWORD(0)
    _advapi32.GetTokenInformation(token, _TOKEN_DEFAULT_DACL_INFO, None, 0, ctypes.byref(size))
    old_acl = ctypes.c_void_p()
    if size.value:
        buffer = ctypes.create_string_buffer(size.value)
        if _advapi32.GetTokenInformation(
            token, _TOKEN_DEFAULT_DACL_INFO, buffer, size, ctypes.byref(size)
        ):
            old_acl = ctypes.cast(buffer, ctypes.POINTER(ctypes.c_void_p))[0]

    unique: list[bytes] = []
    for sid in sids:
        if sid not in unique:
            unique.append(sid)
    buffers = [ctypes.create_string_buffer(sid, len(sid)) for sid in unique]
    entries = (_EXPLICIT_ACCESS_W * len(buffers))()
    for index, buffer in enumerate(buffers):
        entries[index].grfAccessPermissions = _FILE_ALL_ACCESS
        entries[index].grfAccessMode = _GRANT_ACCESS
        entries[index].grfInheritance = 0
        entries[index].Trustee.TrusteeForm = _TRUSTEE_IS_SID
        entries[index].Trustee.TrusteeType = _TRUSTEE_IS_UNKNOWN
        entries[index].Trustee.ptstrName = ctypes.cast(buffer, ctypes.c_void_p)

    new_acl = ctypes.c_void_p()
    result = _advapi32.SetEntriesInAclW(
        len(buffers), entries, old_acl, ctypes.byref(new_acl)
    )
    if result != 0:
        raise SandboxError(
            "sandbox_token_failed",
            f"Could not extend the token default DACL: Win32 {result}",
        )
    try:
        information = _TOKEN_DEFAULT_DACL()
        information.DefaultDacl = new_acl
        if not _advapi32.SetTokenInformation(
            token,
            _TOKEN_DEFAULT_DACL_INFO,
            ctypes.byref(information),
            ctypes.sizeof(information),
        ):
            _raise_win32("sandbox_token_failed", "Could not apply the token default DACL.")
    finally:
        _kernel32.LocalFree(new_acl)


def _create_restricted_token(restricting: list[bytes]) -> wt.HANDLE:
    token = wt.HANDLE()
    if not _advapi32.OpenProcessToken(
        _kernel32.GetCurrentProcess(),
        _TOKEN_QUERY | _TOKEN_DUPLICATE | _TOKEN_ASSIGN_PRIMARY | _TOKEN_ADJUST_DEFAULT,
        ctypes.byref(token),
    ):
        _raise_win32("sandbox_token_failed", "Could not open the process token.")
    try:
        buffers = [ctypes.create_string_buffer(item, len(item)) for item in restricting]
        entries = (_SID_AND_ATTRIBUTES * len(buffers))()
        for index, buffer in enumerate(buffers):
            entries[index].Sid = ctypes.cast(buffer, ctypes.c_void_p)
            entries[index].Attributes = 0
        restricted = wt.HANDLE()
        if not _advapi32.CreateRestrictedToken(
            token,
            _WRITE_RESTRICTED,
            0, None,
            0, None,
            len(buffers), ctypes.cast(entries, ctypes.c_void_p),
            ctypes.byref(restricted),
        ):
            _raise_win32("sandbox_token_failed", "Could not create the restricted token.")
    finally:
        _kernel32.CloseHandle(token)

    label_data, label_buffer = _sid_bytes_from_string(_LOW_INTEGRITY_SID)
    label = _TOKEN_MANDATORY_LABEL()
    label.Label.Sid = ctypes.cast(label_buffer, ctypes.c_void_p)
    label.Label.Attributes = _SE_GROUP_INTEGRITY
    if not _advapi32.SetTokenInformation(
        restricted,
        _TOKEN_INTEGRITY_LEVEL,
        ctypes.byref(label),
        ctypes.sizeof(label),
    ):
        _kernel32.CloseHandle(restricted)
        _raise_win32("sandbox_token_failed", "Could not lower the restricted token to Low integrity.")
    _set_token_default_dacl(restricted, restricting)
    return restricted


def _dacl_from_path(path: str) -> tuple[ctypes.c_void_p, ctypes.c_void_p]:
    """Return ``(security_descriptor, dacl)`` for a path; caller frees the descriptor."""
    descriptor = ctypes.c_void_p()
    dacl = ctypes.c_void_p()
    result = _advapi32.GetNamedSecurityInfoW(
        str(path),
        _SE_FILE_OBJECT,
        _DACL_SECURITY_INFORMATION,
        None, None,
        ctypes.byref(dacl),
        None,
        ctypes.byref(descriptor),
    )
    if result != 0:
        raise SandboxError(
            "sandbox_acl_failed",
            f"Could not read the DACL of {path}: Win32 {result}",
        )
    return descriptor, dacl


def _acl_entries(dacl: ctypes.c_void_p) -> list[tuple[bytes, int, int]]:
    """Return ``(sid, mask, ace_type)`` for every access ACE in ``dacl``."""
    entries: list[tuple[bytes, int, int]] = []
    if not dacl.value:
        return entries
    revision = ctypes.cast(dacl, ctypes.POINTER(ctypes.c_ubyte))[0]
    if revision > _ACL_REVISION:
        return entries
    count = ctypes.cast(
        ctypes.c_void_p(dacl.value + 4), ctypes.POINTER(ctypes.c_ushort)
    )[0]
    offset = 8
    for _ in range(count):
        header = ctypes.cast(
            ctypes.c_void_p(dacl.value + offset), ctypes.POINTER(ctypes.c_ubyte)
        )
        ace_type = header[0]
        ace_size = ctypes.cast(
            ctypes.c_void_p(dacl.value + offset + 2), ctypes.POINTER(ctypes.c_ushort)
        )[0]
        if ace_size < 8:
            break
        if ace_type in (0, 1):  # ACCESS_ALLOWED_ACE / ACCESS_DENIED_ACE
            mask = ctypes.cast(
                ctypes.c_void_p(dacl.value + offset + 4), ctypes.POINTER(ctypes.c_uint)
            )[0]
            sid_pointer = dacl.value + offset + 8
            length = int(_advapi32.GetLengthSid(ctypes.c_void_p(sid_pointer)))
            entries.append((ctypes.string_at(sid_pointer, length), int(mask), ace_type))
        offset += ace_size
    return entries


def _apply_dacl(path: Path, grants: list[bytes], *, deny_child_delete: bool) -> None:
    descriptor, dacl = _dacl_from_path(str(path))
    existing = _acl_entries(dacl)
    wanted = {sid for sid, mask, ace_type in existing if ace_type == 0 and mask & _FILE_GENERIC_WRITE}
    missing = [sid for sid in grants if sid not in wanted]
    has_deny = any(
        sid == _sid_bytes_from_string(_EVERYONE_SID)[0]
        and ace_type == 1
        and mask & _FILE_DELETE_CHILD
        for sid, mask, ace_type in existing
    )
    if not missing and (not deny_child_delete or has_deny):
        _kernel32.LocalFree(descriptor)
        return

    everyone_data, everyone_buffer = _sid_bytes_from_string(_EVERYONE_SID)
    entries: list[_EXPLICIT_ACCESS_W] = []
    keep_alive: list[object] = []
    for sid in missing:
        buffer = ctypes.create_string_buffer(sid, len(sid))
        keep_alive.append(buffer)
        access = _EXPLICIT_ACCESS_W()
        access.grfAccessPermissions = _FILE_GENERIC_WRITE | _DELETE
        access.grfAccessMode = _GRANT_ACCESS
        access.grfInheritance = _SUB_CONTAINERS_AND_OBJECTS_INHERIT
        access.Trustee.TrusteeForm = _TRUSTEE_IS_SID
        access.Trustee.TrusteeType = _TRUSTEE_IS_UNKNOWN
        access.Trustee.ptstrName = ctypes.cast(buffer, ctypes.c_void_p)
        entries.append(access)

    if deny_child_delete and not has_deny:
        access = _EXPLICIT_ACCESS_W()
        access.grfAccessPermissions = _FILE_DELETE_CHILD
        access.grfAccessMode = _DENY_ACCESS
        access.grfInheritance = _CONTAINER_INHERIT_ACE
        access.Trustee.TrusteeForm = _TRUSTEE_IS_SID
        access.Trustee.TrusteeType = _TRUSTEE_IS_UNKNOWN
        access.Trustee.ptstrName = ctypes.cast(everyone_buffer, ctypes.c_void_p)
        entries.append(access)

    if entries:
        array = (_EXPLICIT_ACCESS_W * len(entries))(*entries)
        new_dacl = ctypes.c_void_p()
        result = _advapi32.SetEntriesInAclW(
            len(entries), array, dacl, ctypes.byref(new_dacl)
        )
        if result != 0:
            _kernel32.LocalFree(descriptor)
            raise SandboxError(
                "sandbox_acl_failed",
                f"Could not build the ACL for {path}: Win32 {result}",
            )
        try:
            set_result = _advapi32.SetNamedSecurityInfoW(
                str(path),
                _SE_FILE_OBJECT,
                _DACL_SECURITY_INFORMATION,
                None, None,
                new_dacl,
                None,
            )
        finally:
            _kernel32.LocalFree(new_dacl)
        if set_result != 0:
            _kernel32.LocalFree(descriptor)
            raise SandboxError(
                "sandbox_acl_failed",
                f"Could not apply the ACL to {path}: Win32 {set_result}",
            )
    _kernel32.LocalFree(descriptor)


def _add_allow_ace(path: Path, sid: bytes, mask: int, inheritance: int) -> None:
    """Merge one Allow ACE into the object's DACL; idempotent for the same SID and mask."""
    descriptor, dacl = _dacl_from_path(str(path))
    try:
        if any(
            entry_sid == sid and ace_type == 0 and (entry_mask & mask) == mask
            for entry_sid, entry_mask, ace_type in _acl_entries(dacl)
        ):
            return
        buffer = ctypes.create_string_buffer(sid, len(sid))
        access = _EXPLICIT_ACCESS_W()
        access.grfAccessPermissions = mask
        access.grfAccessMode = _GRANT_ACCESS
        access.grfInheritance = inheritance
        access.Trustee.TrusteeForm = _TRUSTEE_IS_SID
        access.Trustee.TrusteeType = _TRUSTEE_IS_UNKNOWN
        access.Trustee.ptstrName = ctypes.cast(buffer, ctypes.c_void_p)
        array = (_EXPLICIT_ACCESS_W * 1)(access)
        new_dacl = ctypes.c_void_p()
        result = _advapi32.SetEntriesInAclW(1, array, dacl, ctypes.byref(new_dacl))
        if result != 0:
            raise SandboxError(
                "sandbox_acl_failed",
                f"Could not build the DACL for {path}: Win32 {result}",
            )
        try:
            set_result = _advapi32.SetNamedSecurityInfoW(
                str(path),
                _SE_FILE_OBJECT,
                _DACL_SECURITY_INFORMATION,
                None,
                None,
                new_dacl,
                None,
            )
        finally:
            _kernel32.LocalFree(new_dacl)
        if set_result != 0:
            raise SandboxError(
                "sandbox_acl_failed",
                f"Could not apply the DACL to {path}: Win32 {set_result}",
            )
    finally:
        _kernel32.LocalFree(descriptor)


def _label_is_low(path: Path) -> bool:
    descriptor = ctypes.c_void_p()
    sacl = ctypes.c_void_p()
    result = _advapi32.GetNamedSecurityInfoW(
        str(path),
        _SE_FILE_OBJECT,
        _LABEL_SECURITY_INFORMATION,
        None, None,
        None,
        ctypes.byref(sacl),
        ctypes.byref(descriptor),
    )
    if result != 0 or not sacl.value:
        if descriptor.value:
            _kernel32.LocalFree(descriptor)
        return False
    try:
        count = ctypes.cast(
            ctypes.c_void_p(sacl.value + 4), ctypes.POINTER(ctypes.c_ushort)
        )[0]
        offset = 8
        low_data, _ = _sid_bytes_from_string(_LOW_INTEGRITY_SID)
        for _ in range(count):
            header = ctypes.cast(
                ctypes.c_void_p(sacl.value + offset), ctypes.POINTER(ctypes.c_ubyte)
            )
            ace_type = header[0]
            ace_size = ctypes.cast(
                ctypes.c_void_p(sacl.value + offset + 2), ctypes.POINTER(ctypes.c_ushort)
            )[0]
            if ace_type == _SYSTEM_MANDATORY_LABEL_ACE_TYPE:
                sid_pointer = sacl.value + offset + 8
                length = int(_advapi32.GetLengthSid(ctypes.c_void_p(sid_pointer)))
                if ctypes.string_at(sid_pointer, length) == low_data:
                    return True
            if ace_size < 4:
                break
            offset += ace_size
        return False
    finally:
        _kernel32.LocalFree(descriptor)


def _set_low_label(path: Path) -> None:
    if _label_is_low(path):
        return
    low_data, low_buffer = _sid_bytes_from_string(_LOW_INTEGRITY_SID)
    size = 8 + 8 + len(low_data)
    acl = ctypes.create_string_buffer(size)
    if not _advapi32.InitializeAcl(acl, size, _ACL_REVISION):
        _raise_win32("sandbox_label_failed", f"Could not initialize the label ACL for {path}.")
    if not _advapi32.AddMandatoryAce(
        acl,
        _ACL_REVISION,
        _OBJECT_INHERIT_ACE | _CONTAINER_INHERIT_ACE,
        0,
        ctypes.cast(low_buffer, ctypes.c_void_p),
    ):
        _raise_win32("sandbox_label_failed", f"Could not build the label ACE for {path}.")
    result = _advapi32.SetNamedSecurityInfoW(
        str(path),
        _SE_FILE_OBJECT,
        _LABEL_SECURITY_INFORMATION,
        ctypes.c_void_p(),
        ctypes.c_void_p(),
        ctypes.c_void_p(),
        ctypes.cast(acl, ctypes.c_void_p),
    )
    if result == 5:
        # 修复原因：所有者的隐式权限只有 READ_CONTROL 与 WRITE_DAC，而 SACL
        # 标签还需要 WRITE_OWNER。所有者本来就能改 DACL，这里先给自己补一条
        # 最小的 WRITE_OWNER ACE 再重试，避免普通用户工作区必须提权或手动
        # icacls；补授权失败仍按失败关闭处理。
        try:
            _add_allow_ace(path, _user_sid_bytes(), _WRITE_OWNER, 0)
        except SandboxError as exc:
            raise SandboxError(
                "sandbox_workspace_rights",
                f"Could not obtain WRITE_OWNER on {path}: {exc.message}",
                hint=(
                    "The workspace must be on a local NTFS volume and grant the current "
                    "user WRITE_DAC; move the workspace under the user profile or ask its "
                    "owner to grant Full control."
                ),
            ) from exc
        result = _advapi32.SetNamedSecurityInfoW(
            str(path),
            _SE_FILE_OBJECT,
            _LABEL_SECURITY_INFORMATION,
            ctypes.c_void_p(),
            ctypes.c_void_p(),
            ctypes.c_void_p(),
            ctypes.cast(acl, ctypes.c_void_p),
        )
    if result != 0:
        raise SandboxError(
            "sandbox_label_failed",
            f"Could not label {path} Low: Win32 {result}",
        )


def _make_env_block(env: Mapping[str, str]) -> ctypes.Array:
    text = "".join(f"{key}={value}\0" for key, value in env.items()) + "\0"
    return ctypes.create_unicode_buffer(text)


def _create_pipe(inherit_write: bool) -> tuple[wt.HANDLE, wt.HANDLE]:
    attributes = _SECURITY_ATTRIBUTES()
    attributes.nLength = ctypes.sizeof(attributes)
    attributes.bInheritHandle = True
    read = wt.HANDLE()
    write = wt.HANDLE()
    if not _kernel32.CreatePipe(
        ctypes.byref(read), ctypes.byref(write), ctypes.byref(attributes), 0
    ):
        _raise_win32("sandbox_spawn_failed", "Could not create a sandbox pipe.")
    _kernel32.SetHandleInformation(read, 0x1, 0)
    if not inherit_write:
        _kernel32.SetHandleInformation(write, 0x1, 0)
    return read, write


def _handle_value(handle) -> int:
    if isinstance(handle, ctypes.c_void_p):
        return int(handle.value or 0)
    return int(handle or 0)


def _fd(handle) -> int:
    function = ctypes.CDLL("ucrtbase", use_errno=True)._open_osfhandle
    function.argtypes = [ctypes.c_void_p, ctypes.c_int]
    function.restype = ctypes.c_int
    fd = function(ctypes.c_void_p(_handle_value(handle)), os.O_RDONLY | os.O_BINARY)
    if fd == -1:
        raise OSError(ctypes.get_errno(), "Could not convert the sandbox pipe to a file descriptor")
    return fd


def _null_handle() -> int:
    attributes = _SECURITY_ATTRIBUTES()
    attributes.nLength = ctypes.sizeof(attributes)
    attributes.bInheritHandle = True
    handle = _kernel32.CreateFileW(
        "NUL", 0x80000000, 0, ctypes.byref(attributes), 3, 0x80, None
    )
    return _handle_value(handle)


class _AclSandboxProcess:
    """Process handle with the sandbox pipes, job and private temp directory."""

    def __init__(
        self,
        *,
        process_handle: int,
        pid: int,
        stdout,
        stderr,
        job: WindowsJob | None,
        temp_dir: Path | None = None,
    ) -> None:
        self._handle = int(process_handle)
        self._pid = int(pid)
        self.stdout = stdout
        self.stderr = stderr
        self._job = job
        self._temp_dir = temp_dir
        self._exit_code: int | None = None
        self._closed = False

    @property
    def pid(self) -> int:
        return self._pid

    def poll(self) -> int | None:
        if self._exit_code is not None:
            return self._exit_code
        code = wt.DWORD(0)
        if _kernel32.GetExitCodeProcess(self._handle, ctypes.byref(code)):
            if code.value != _STILL_ACTIVE:
                self._exit_code = int(code.value)
                return self._exit_code
        return None

    def wait(self, timeout: float | None = None) -> int:
        if self._exit_code is not None:
            return self._exit_code
        wait_ms = 0xFFFFFFFF if timeout is None else max(0, int(timeout * 1000))
        if _kernel32.WaitForSingleObject(self._handle, wait_ms) == _WAIT_TIMEOUT:
            raise TimeoutError("process still running")
        return self.poll() or 0

    def terminate(self, timeout: float = 5.0) -> None:
        if self._job is not None:
            self._job.terminate()
        else:
            _kernel32.TerminateProcess(self._handle, 1)
        try:
            self.wait(timeout)
        except TimeoutError:
            pass

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        if self._job is not None:
            self._job.close()
            self._job = None
        for stream in (self.stdout, self.stderr):
            try:
                if stream is not None:
                    stream.close()
            except (OSError, ValueError):
                pass
        try:
            _kernel32.CloseHandle(self._handle)
        except OSError:
            pass
        if self._temp_dir is not None:
            shutil.rmtree(self._temp_dir, ignore_errors=True)
            self._temp_dir = None


class WindowsAclSandbox:
    """Windows workspace-write sandbox backed by restricted tokens and ACLs."""

    backend = "windows-acl"

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._granted: set[str] = set()
        self._temp_dirs: list[Path] = []
        self._probe_error = ""
        self._probe_reason = ""
        self._read_grants: set[str] = set()
        self._runtime_read_granted = False

    def grant_read(self, path: Path, *, session_id: str = "default") -> Path:
        """Grant the sandbox read/execute access to one existing directory.

        The ACE is added for the current user, so the normal token check passes
        while the write-restricted checks still only allow workspace and temp
        writes. Access is additive and remains for later commands in this
        process; callers must present a user-approved path.
        """
        del session_id  # Grants are effective for the whole backend process.
        root = Path(path).expanduser().resolve()
        if not root.is_dir():
            raise sandbox_unavailable(f"目录不存在：{root}")
        key = os.path.normcase(str(root))
        with self._lock:
            if key in self._read_grants:
                return root
        _add_allow_ace(
            root,
            _user_sid_bytes(),
            _FILE_GENERIC_READ | _FILE_GENERIC_EXECUTE,
            _SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        )
        with self._lock:
            self._read_grants.add(key)
        return root

    def _ensure_runtime_read(self) -> None:
        """Make the app-owned runtime readable by the command sandbox."""
        if self._runtime_read_granted:
            return
        self._runtime_read_granted = True
        try:
            from tools.runtimes import runtime_paths, runtime_root

            if not runtime_paths():
                return
            _add_allow_ace(
                runtime_root(),
                _user_sid_bytes(),
                _FILE_GENERIC_READ | _FILE_GENERIC_EXECUTE,
                _SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            )
        except Exception as exc:
            # The bundle may already be readable or the process may lack
            # WRITE_DAC; commands still run, but a bundled Python that needs to
            # load its DLLs can fail. Do not turn an optional ACL repair into a
            # sandbox-wide outage.
            logger.warning("Could not grant read access to the runtime bundle: %s", exc)

    def _workspace_grants(self, root: Path) -> tuple[str, bytes]:
        sid = workspace_write_sid(root)
        data, _ = _sid_bytes_from_string(sid)
        return sid, data

    def _grant_root(self, root: Path, *, grant: bool) -> None:
        if grant:
            sid, _ = self._workspace_grants(root)
            data, _ = _sid_bytes_from_string(sid)
            _apply_dacl(root, [data], deny_child_delete=True)
            _set_low_label(root)
        else:
            _apply_dacl(root, [], deny_child_delete=False)

    def status(self) -> SandboxStatus:
        if not _IS_WINDOWS:
            return SandboxStatus(
                False,
                self.backend,
                sys.platform,
                "命令沙盒仅支持 Windows。",
                reasons=("unsupported_platform",),
            )
        if self._probe_error:
            return SandboxStatus(
                False,
                self.backend,
                "win32",
                self._probe_error,
                reasons=(self._probe_reason or "sandbox_unavailable",),
            )
        if not self._can_create_token():
            return SandboxStatus(
                False,
                self.backend,
                "win32",
                self._probe_error or "无法创建受限令牌，命令不会执行。",
                reasons=(self._probe_reason or "sandbox_token_unavailable",),
            )
        return SandboxStatus(
            not self._probe_error,
            self.backend,
            "win32",
            "受限令牌 + 工作区 ACL；仅允许写入工作区和任务临时目录，读取与网络不受限。",
            reasons=() if not self._probe_error else ("sandbox_unavailable",),
        )

    def _can_create_token(self) -> bool:
        try:
            user = _user_sid_bytes()
            everyone, _ = _sid_bytes_from_string(_EVERYONE_SID)
            sids = [user, everyone]
            logon = _logon_sid_bytes()
            if logon is not None:
                sids.append(logon)
            token = _create_restricted_token(sids)
            _kernel32.CloseHandle(token)
            return True
        except SandboxError as exc:
            self._probe_error, self._probe_reason = _probe_failure(
                _current_token_is_restricted(), exc.message
            )
            return False
        except OSError as exc:
            self._probe_error, self._probe_reason = _probe_failure(
                _current_token_is_restricted(), str(exc)
            )
            return False

    def prepare_workspace(self, policy: SandboxPolicy) -> None:
        if not self.status().ready:
            raise sandbox_unavailable(
                "命令沙盒不可用：" + (self._probe_error or "当前平台没有可用的沙盒后端。"),
            )
        self._ensure_runtime_read()
        root = policy.workspace.resolve()
        if not root.is_dir():
            raise sandbox_unavailable(f"工作区不存在：{root}")
        key = os.path.normcase(str(root))
        with self._lock:
            if key in self._granted:
                return
        try:
            self._grant_root(root, grant=True)
        except SandboxError:
            raise
        except Exception as exc:
            raise sandbox_unavailable(f"无法设置工作区 ACL：{exc}") from exc
        with self._lock:
            self._granted.add(key)

    def _create_temp(self, policy: SandboxPolicy) -> Path:
        base = Path(tempfile.gettempdir()).resolve()
        root = policy.workspace.resolve()
        try:
            base.relative_to(root)
        except ValueError:
            pass
        else:
            raise sandbox_unavailable("系统临时目录位于工作区内，无法建立独立临时目录。")
        directory = Path(tempfile.mkdtemp(prefix="alembic-sbx-", dir=str(base)))
        sid = temp_write_sid(directory)
        data, _ = _sid_bytes_from_string(sid)
        try:
            _apply_dacl(directory, [data], deny_child_delete=True)
            _set_low_label(directory)
        except Exception:
            shutil.rmtree(directory, ignore_errors=True)
            raise
        with self._lock:
            self._temp_dirs.append(directory)
        return directory

    def spawn(
        self,
        *,
        command: str,
        cwd: Path,
        env: Mapping[str, str],
        policy: SandboxPolicy,
        stdout_path: Path | None = None,
        stderr_path: Path | None = None,
        stdin: bool = False,
        tty: bool = False,
        shell: bool = False,
    ) -> SandboxProcess:
        if not _IS_WINDOWS:
            raise sandbox_unavailable("Windows 命令沙盒不可用于当前平台。")
        self.prepare_workspace(policy)
        if shell:
            comspec = os.environ.get("COMSPEC", r"C:\Windows\System32\cmd.exe")
            command = f'"{comspec}" /d /s /c "{command}"'

        temp_dir = self._create_temp(policy)
        env = dict(env)
        env.update({
            "TEMP": str(temp_dir),
            "TMP": str(temp_dir),
            "TMPDIR": str(temp_dir),
        })
        workspace_sid = workspace_write_sid(policy.workspace)
        temp_sid = temp_write_sid(temp_dir)
        user_sid = _user_sid_bytes()
        everyone_sid, _ = _sid_bytes_from_string(_EVERYONE_SID)
        workspace_data, _ = _sid_bytes_from_string(workspace_sid)
        temp_data, _ = _sid_bytes_from_string(temp_sid)
        logon_sid = _logon_sid_bytes()
        restricting = [everyone_sid, workspace_data, temp_data]
        if logon_sid is not None:
            restricting.append(logon_sid)
        token = _create_restricted_token(restricting)

        stdout_handle = stderr_handle = stdin_handle = 0
        stdout_stream = stderr_stream = None
        process_handle = 0
        try:
            stdout_handle, stdout_write = _create_pipe(True)
            stderr_handle, stderr_write = _create_pipe(True)
            stdin_handle = _null_handle()
            startup = _STARTUPINFO()
            startup.cb = ctypes.sizeof(startup)
            startup.lpDesktop = "winsta0\\default"
            startup.dwFlags = _STARTF_USESTDHANDLES
            startup.hStdInput = stdin_handle
            startup.hStdOutput = stdout_write
            startup.hStdError = stderr_write
            env_block = _make_env_block(env)
            process_info = _PROCESS_INFORMATION()
            command_line = ctypes.create_unicode_buffer(command)
            ok = _advapi32.CreateProcessAsUserW(
                token,
                None,
                command_line,
                None,
                None,
                True,
                _CREATE_UNICODE_ENVIRONMENT | _CREATE_NO_WINDOW | _CREATE_SUSPENDED,
                ctypes.cast(env_block, ctypes.c_void_p),
                str(cwd),
                ctypes.byref(startup),
                ctypes.byref(process_info),
            )
            _kernel32.CloseHandle(stdout_write)
            _kernel32.CloseHandle(stderr_write)
            if not ok:
                _raise_win32(
                    "sandbox_spawn_failed",
                    "Restricted-token process creation failed.",
                    hint="The workspace ACL or token could not be prepared; the command was not run.",
                )
            process_handle = _handle_value(process_info.hProcess)
            job = WindowsJob.create()
            if job is None or not job.assign_handle(process_handle):
                if job is not None:
                    job.close()
                _kernel32.TerminateProcess(process_handle, 1)
                raise SandboxError("sandbox_job_failed", "Could not add the process to a Job Object.")
            _kernel32.ResumeThread(process_info.hThread)
            _kernel32.CloseHandle(process_info.hThread)
            stdout_stream = os.fdopen(_fd(stdout_handle), "rb", buffering=0)
            stderr_stream = os.fdopen(_fd(stderr_handle), "rb", buffering=0)
            if stdin_handle:
                _kernel32.CloseHandle(stdin_handle)
                stdin_handle = 0
            return _AclSandboxProcess(
                process_handle=process_handle,
                pid=int(process_info.dwProcessId),
                stdout=stdout_stream,
                stderr=stderr_stream,
                job=job,
                temp_dir=temp_dir,
            )
        except Exception:
            for handle in (stdout_handle, stderr_handle, stdin_handle):
                if handle:
                    try:
                        _kernel32.CloseHandle(handle)
                    except OSError:
                        pass
            if process_handle:
                try:
                    _kernel32.TerminateProcess(process_handle, 1)
                except OSError:
                    pass
                try:
                    _kernel32.CloseHandle(process_handle)
                except OSError:
                    pass
            shutil.rmtree(temp_dir, ignore_errors=True)
            raise
        finally:
            try:
                _kernel32.CloseHandle(token)
            except OSError:
                pass

    def close(self) -> None:
        with self._lock:
            directories = list(self._temp_dirs)
            self._temp_dirs.clear()
        for directory in directories:
            shutil.rmtree(directory, ignore_errors=True)


