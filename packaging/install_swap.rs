//! Build-time, unprivileged Linux source installer helper.
//! Atomic rename of user-owned application directories only. No data paths,
//! recursive operations, external commands, privilege changes, or dependencies.
use std::{
    env, ffi::CString, fs::{self,File}, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt, io::AsRawFd},
    path::Path,
};
unsafe extern "C" {
    fn geteuid()->u32;
    fn renameat2(olddirfd:i32,oldpath:*const std::ffi::c_char,newdirfd:i32,newpath:*const std::ffi::c_char,flags:u32)->i32;
}
const RENAME_NOREPLACE:u32=1;
const RENAME_EXCHANGE:u32=2;
fn invalid(message:&str)->io::Error {io::Error::new(io::ErrorKind::InvalidInput,message)}
fn owned_dir(path:&Path,uid:u32)->io::Result<()>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_dir()||m.uid()!=uid{return Err(invalid("not an owned application directory"))}
    Ok(())
}
fn swap(mode:&str,from:&Path,to:&Path)->io::Result<()>{
    let uid=unsafe{geteuid()};
    if uid==0{return Err(invalid("must run as normal user"))}
    let parent=from.parent().ok_or_else(||invalid("missing parent"))?;
    if Some(parent)!=to.parent()||!parent.is_absolute(){return Err(invalid("directories must share an absolute parent"))}
    owned_dir(parent,uid)?;owned_dir(from,uid)?;
    let old=from.file_name().ok_or_else(||invalid("invalid from name"))?;
    let new=to.file_name().ok_or_else(||invalid("invalid to name"))?;
    // Only known app installation/staging names, never wiregauge/vigia/flownet
    // data roots. Backup names are app trees as well.
    fn app_name(name:&std::ffi::OsStr)->bool {
        let s=name.as_bytes();
        s==b"wiregauge-app"||s.starts_with(b".wiregauge-app.")||s.starts_with(b"wiregauge-app.backup.")
    }
    if old==new||!app_name(old)||!app_name(new){return Err(invalid("invalid application directory name"))}
    let flags=match mode{
        "exchange"=>{owned_dir(to,uid)?;RENAME_EXCHANGE},
        "noreplace"=>RENAME_NOREPLACE,
        _=>return Err(invalid("invalid mode")),
    };
    let dir=File::open(parent)?;
    let a=CString::new(old.as_bytes()).map_err(|_|invalid("invalid src"))?;
    let b=CString::new(new.as_bytes()).map_err(|_|invalid("invalid dst"))?;
    // Atomic exchange or no-clobber rename, using a single open parent directory.
    if unsafe{renameat2(dir.as_raw_fd(),a.as_ptr(),dir.as_raw_fd(),b.as_ptr(),flags)}!=0 {
        return Err(io::Error::last_os_error())
    }
    Ok(())
}
fn main(){
    let args:Vec<_>=env::args_os().collect();
    if args.len()!=4{eprintln!("usage: install-swap exchange|noreplace src dst");std::process::exit(2)}
    if let Err(err)=swap(&args[1].to_string_lossy(),Path::new(&args[2]),Path::new(&args[3])){
        eprintln!("WireGauge install swap: {err}");std::process::exit(1)
    }
}
