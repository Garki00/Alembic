// desktop/tray-menu-preload.js
// 托盘右键菜单的最小桥接：菜单项不直接接触 Node 或 Electron。
"use strict";

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("trayMenu", {
  action: (name) => ipcRenderer.invoke("tray-menu:action", name),
  close: () => ipcRenderer.send("tray-menu:close"),
  onTheme: (callback) => {
    ipcRenderer.on("tray-menu:theme", (_event, theme) => callback(String(theme || "")));
  },
});
