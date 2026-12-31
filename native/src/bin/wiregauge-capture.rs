//! Privileged, root-installed helper. Only launches the system NetHogs binary;
//! EOF/stop on the private stdin pipe kills and reaps it, including on daemon exit.
use std::{env, io::{self, Read}, path::Path, process::{Command, Stdio}, sync::mpsc, thread, time::Duration};
fn valid(name:&str)->bool {
    !name.is_empty() && name.len()<=64 && !name.starts_with('-') &&
    name.bytes().all(|c|c.is_ascii_alphanumeric() || b"_.:@-".contains(&c))
}
fn run()->io::Result<()> {
    let args:Vec<_>=env::args().collect();
    if args.len()!=2 || !valid(&args[1]) || !Path::new("/sys/class/net").join(&args[1]).is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput,"invalid interface"));
    }
    let mut child=Command::new("/usr/bin/nethogs").args(["-t","-v","2","-C","-d","2",&args[1]])
        .stdin(Stdio::null()).stdout(Stdio::inherit()).stderr(Stdio::inherit()).env_clear()
        .env("PATH","/usr/bin:/usr/sbin").env("LC_ALL","C").spawn()?;
    let (tx,rx)=mpsc::channel();
    thread::spawn(move || {
        let mut byte=[0u8];
        // Any input, including EOF, ends capture. No commands or secrets accepted.
        let _=io::stdin().lock().read(&mut byte);let _=tx.send(());
    });
    loop {
        if let Some(status)=child.try_wait()? {
            return if status.success(){Ok(())}else{Err(io::Error::other("NetHogs exited"))}
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(())|Err(mpsc::RecvTimeoutError::Disconnected)=>{
                let _=child.kill();let _=child.wait();return Ok(())
            },
            Err(mpsc::RecvTimeoutError::Timeout)=>{}
        }
    }
}
fn main(){if let Err(e)=run(){eprintln!("WireGauge capture: {e}");std::process::exit(1)}}
#[cfg(test)] mod tests{
 use super::*; #[test] fn rejects_options_and_paths(){for n in ["","-h","../etc","tun 0","tun0;sh"]{assert!(!valid(n))}assert!(valid("tun0"));assert!(valid("proton0"))}
}
