// 托盘右键菜单的渲染进程逻辑：只把用户选择转给主进程，其余动作由主进程执行。
"use strict";

const api = window.trayMenu;

for (const button of document.querySelectorAll("[data-action]")) {
  button.addEventListener("click", () => {
    api.action(button.dataset.action);
  });
}

window.addEventListener("keydown", (event) => {
  if (event.key === "Escape") api.close();
});

// 菜单里再弹 Chromium 的默认右键菜单没有意义。
window.addEventListener("contextmenu", (event) => event.preventDefault());

api.onTheme((theme) => {
  document.documentElement.dataset.theme = theme === "dark" ? "dark" : "light";
});
