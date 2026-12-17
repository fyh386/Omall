#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::process::Command;

#[cfg(windows)]
fn run_rc(rc: &PathBuf, out_lib: &PathBuf) -> std::io::Result<std::process::Output> {
    Command::new(rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(out_lib)
        .arg("omall.rc")
        .output()
}

fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=omall.rc");
        for ico in [
            "assets/omall.ico",
            "assets/omall-text.ico",
            "assets/omall-markdown.ico",
            "assets/omall-office.ico",
            "assets/omall-archive.ico",
            "assets/omall-media.ico",
            "assets/omall-download.ico",
        ] {
            println!("cargo:rerun-if-changed={ico}");
        }
        let rc: PathBuf = std::env::var_os("RC")
            .map(PathBuf::from)
            .or_else(|| embed_resource::find_windows_sdk_tool("rc.exe"))
            .expect("未找到 Windows SDK rc.exe")
            .components()
            .collect();
        let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("missing OUT_DIR"));
        let out_lib = out_dir.join("omall_res.lib");

        // 首次启动 rc.exe 在部分安全软件环境下会短暂返回拒绝访问，重试即可
        let mut last_err = None;
        let mut output = None;
        for _ in 0..3 {
            match run_rc(&rc, &out_lib) {
                Ok(o) => {
                    output = Some(o);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let output = match output {
            Some(o) => o,
            None => panic!("启动 rc.exe 失败：{}", last_err.unwrap()),
        };
        if !output.status.success() {
            panic!(
                "编译 Windows 资源失败：{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        println!("cargo:rustc-link-arg-bins={}", out_lib.display());
    }
}
