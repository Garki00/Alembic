#![forbid(unsafe_code)]

use alembic_backend::{Workspace, reply};
use std::{
    env,
    io::{self, BufRead, Write},
    path::PathBuf,
    process::ExitCode,
};

const FRAME_LIMIT: u64 = 1024 * 1024;

fn serve(workspace: &Workspace) -> io::Result<()> {
    use std::io::Read;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input
            .by_ref()
            .take(FRAME_LIMIT + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        // 超长请求排空至行尾，不能将剩余字节当成下一次调用。
        let response = if line.len() as u64 > FRAME_LIMIT {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            serde_json::json!({"id":null,"error":{"code":"request_too_large","message":"Request exceeds 1 MiB."}})
        } else {
            reply(workspace, &line)
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let usage = "用法：alembic-backend --desktop、--http、--workspace <工作区目录> 或 --import <旧数据根目录>（须指定空的 ALEMBIC_HOME）。";
    match (args.next(), args.next(), args.next()) {
        (Some(flag), None, None) if flag == "--help" => {
            println!("{usage}");
            ExitCode::SUCCESS
        }
        (Some(flag), Some(path), None) if flag == "--workspace" && !path.is_empty() => {
            let Ok(ws) = Workspace::open(PathBuf::from(path)) else {
                eprintln!("无法打开工作区或确认用户数据保护范围。");
                return ExitCode::FAILURE;
            };
            match serve(&ws) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("工具通信失败：{e}");
                    ExitCode::FAILURE
                }
            }
        }
        (Some(flag), Some(path), None) if flag == "--import" && !path.is_empty() => {
            match alembic_backend::migration::import(&PathBuf::from(path)) {
                Ok(()) => {
                    println!("已导入独立副本，定时任务已暂停，MCP 服务已禁用。");
                    ExitCode::SUCCESS
                }
                Err(_) => {
                    eprintln!("导入失败，请关闭源应用并检查旧数据、目录权限和独立空目标。");
                    ExitCode::FAILURE
                }
            }
        }
        (Some(flag), None, None) if flag == "--desktop" || flag == "--http" => {
            if flag == "--desktop" {
                if alembic_backend::migration::check_desktop_home().is_err() {
                    eprintln!("请指定与旧版数据隔离的 ALEMBIC_HOME。");
                    return ExitCode::FAILURE;
                }
                // Electron 独占管道写端。主进程崩溃也会关闭管道，避免孤儿调度器继续写入。
                std::thread::spawn(|| {
                    let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
                    std::process::exit(0);
                });
            }
            match alembic_backend::http::serve() {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => {
                    eprintln!("启动失败，请检查数据路径、端口和 ALEMBIC_TOKEN。");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("{usage}");
            ExitCode::FAILURE
        }
    }
}
