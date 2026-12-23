const { spawn } = require("node:child_process");
const path = require("node:path");

function desktopHome(env) {
  if (!env.APPDATA) throw new Error("未找到应用数据目录");
  const legacy = path.resolve(env.APPDATA, "Alembic");
  const home = path.resolve(env.ALEMBIC_HOME || path.join(env.APPDATA, "Alembic-Rust"));
  for (const [parent, child] of [[legacy, home], [home, legacy]]) {
    const relative = path.relative(parent, child);
    if (!path.isAbsolute(relative) && relative !== ".." && !relative.startsWith(".." + path.sep)) {
      throw new Error("Rust 后端必须使用独立数据目录，请先导入旧版数据副本。");
    }
  }
  return home;
}

function portFromLine(line) {
  const match = /^http:\/\/127\.0\.0\.1:([1-9]\d{0,4})$/.exec(line);
  if (!match || Number(match[1]) > 65535) throw new Error("后端返回了无效监听地址");
  return Number(match[1]);
}

function launch(command, env, token, stderr, timeout) {
  const child = spawn(command, ["--desktop"], {
    cwd: path.dirname(command),
    env: { ...env, ALEMBIC_HOME: desktopHome(env), ALEMBIC_TOKEN: token, WEB_PORT: "0" },
    stdio: ["pipe", "pipe", stderr],
    windowsHide: true,
  });
  const ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => fail(new Error("等待后端启动超时")), timeout);
    function fail(error) {
      clearTimeout(timer);
      reject(error);
      if (child.pid && child.exitCode === null) child.kill();
    }
    child.once("error", fail);
    child.once("exit", () => {
      clearTimeout(timer);
      reject(new Error("后端在启动时退出"));
    });
    let data = "";
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", function read(chunk) {
      data += chunk;
      if (data.length > 128) return fail(new Error("后端地址过长"));
      if (!data.includes("\n")) return;
      child.stdout.off("data", read);
      clearTimeout(timer);
      try {
        resolve(portFromLine(data.split("\n", 1)[0].replace(/\r$/, "")));
      } catch (error) { fail(error); }
    });
  });
  return { child, ready };
}

module.exports = { desktopHome, portFromLine, launch };
