# config/roles.py
"""Persistent role-play characters.

A role stores a display name, a required description, ordered key-value
attributes, and an optional avatar data URL. Role conversations live in their
own session directory and never appear in the workspace session list.
"""

from __future__ import annotations

import re
import uuid
from pathlib import Path
from typing import Any, Mapping

from config.settings import settings
from config.store import _JsonFile, _now

ROLES_VERSION = 1
MAX_ROLE_NAME_CHARS = 80
MAX_ROLE_DESCRIPTION_CHARS = 4_000
MAX_ROLE_ATTRIBUTES = 40
MAX_ATTRIBUTE_KEY_CHARS = 80
MAX_ATTRIBUTE_VALUE_CHARS = 2_000
MAX_AVATAR_CHARS = 2_000_000
_AVATAR_PATTERN = re.compile(r"^data:image/(?:png|jpeg|jpg);base64,[A-Za-z0-9+/=\s]+$")

__all__ = ["RoleStore"]


class RoleStore:
    """CRUD for role definitions stored in ``data/roles.json``."""

    def __init__(self, path: str | Path | None = None) -> None:
        self.file = _JsonFile(path or (Path(settings.data_dir) / "roles.json"))

    def _normalized_attribute(self, item: Any) -> dict[str, str] | None:
        if not isinstance(item, Mapping):
            return None
        key = str(item.get("key") or "").strip()
        value = str(item.get("value") or "").strip()
        if not key:
            return None
        return {
            "key": key[:MAX_ATTRIBUTE_KEY_CHARS],
            "value": value[:MAX_ATTRIBUTE_VALUE_CHARS],
        }

    def _normalize_role(self, item: Any) -> dict[str, Any] | None:
        if not isinstance(item, Mapping):
            return None
        role_id = str(item.get("id") or "").strip()
        name = str(item.get("name") or "").strip()
        if not role_id or not name:
            return None
        description = str(item.get("description") or "").replace("\x00", "")
        avatar = str(item.get("avatar") or "")
        if avatar and not _AVATAR_PATTERN.match(avatar):
            avatar = ""
        attributes = [
            normalized
            for normalized in (
                self._normalized_attribute(entry) for entry in item.get("attributes") or []
            )
            if normalized is not None
        ][:MAX_ROLE_ATTRIBUTES]
        return {
            "id": role_id,
            "name": name[:MAX_ROLE_NAME_CHARS],
            "description": description[:MAX_ROLE_DESCRIPTION_CHARS],
            "attributes": attributes,
            "avatar": avatar[:MAX_AVATAR_CHARS],
            "created_at": str(item.get("created_at") or ""),
            "updated_at": str(item.get("updated_at") or ""),
        }

    def _load(self) -> dict[str, Any]:
        data = self.file.load({"version": ROLES_VERSION, "roles": []})
        roles: list[dict[str, Any]] = []
        seen: set[str] = set()
        for entry in data.get("roles") or []:
            role = self._normalize_role(entry)
            if role is None or role["id"] in seen:
                continue
            seen.add(role["id"])
            roles.append(role)
        return {"version": ROLES_VERSION, "roles": roles}

    def _save(self, state: Mapping[str, Any]) -> None:
        self.file.save({"version": ROLES_VERSION, "roles": list(state.get("roles") or [])})

    def _validated(
        self,
        name: Any,
        description: Any,
        attributes: Any = None,
        avatar: Any = None,
    ) -> dict[str, Any]:
        label = str(name or "").strip()
        if not label:
            raise ValueError("角色名不能为空")
        if len(label) > MAX_ROLE_NAME_CHARS:
            raise ValueError(f"角色名不能超过 {MAX_ROLE_NAME_CHARS} 个字符")
        body = str(description or "").replace("\x00", "").strip()
        if not body:
            raise ValueError("角色说明不能为空")
        if len(body) > MAX_ROLE_DESCRIPTION_CHARS:
            raise ValueError(f"角色说明不能超过 {MAX_ROLE_DESCRIPTION_CHARS} 个字符")
        rows: list[dict[str, str]] = []
        for entry in attributes or []:
            normalized = self._normalized_attribute(entry)
            if normalized is not None:
                rows.append(normalized)
        if len(rows) > MAX_ROLE_ATTRIBUTES:
            raise ValueError(f"角色信息不能超过 {MAX_ROLE_ATTRIBUTES} 组")
        picture = str(avatar or "").strip()
        if picture and not _AVATAR_PATTERN.match(picture):
            raise ValueError("头像只支持 JPG / JPEG / PNG")
        if len(picture) > MAX_AVATAR_CHARS:
            raise ValueError("头像文件过大")
        return {
            "name": label,
            "description": body,
            "attributes": rows,
            "avatar": picture,
        }

    def state(self) -> dict[str, Any]:
        """Return ``{"roles": [...]}`` for the frontend."""
        return self._load()

    def get(self, role_id: str) -> dict[str, Any] | None:
        return next(
            (role for role in self._load()["roles"] if role["id"] == role_id),
            None,
        )

    def create(
        self,
        name: Any,
        description: Any,
        attributes: Any = None,
        avatar: Any = None,
    ) -> dict[str, Any]:
        state = self._load()
        values = self._validated(name, description, attributes, avatar)
        role = {
            "id": f"r-{uuid.uuid4().hex[:12]}",
            **values,
            "created_at": _now(),
            "updated_at": _now(),
        }
        state["roles"].append(role)
        self._save(state)
        return dict(role)

    def update(
        self,
        role_id: str,
        *,
        name: Any = None,
        description: Any = None,
        attributes: Any = None,
        avatar: Any = None,
    ) -> dict[str, Any]:
        state = self._load()
        target = next((role for role in state["roles"] if role["id"] == role_id), None)
        if target is None:
            raise KeyError(role_id)
        values = self._validated(
            target["name"] if name is None else name,
            target["description"] if description is None else description,
            target["attributes"] if attributes is None else attributes,
            target["avatar"] if avatar is None else avatar,
        )
        target.update(values)
        target["updated_at"] = _now()
        self._save(state)
        return dict(target)

    def delete(self, role_id: str) -> None:
        state = self._load()
        remaining = [role for role in state["roles"] if role["id"] != role_id]
        if len(remaining) == len(state["roles"]):
            raise KeyError(role_id)
        state["roles"] = remaining
        self._save(state)
