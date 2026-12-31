//! Bounded commands keep WG1 compatible with the existing source launcher.
use std::{io::{self,BufRead,Write},time::Instant};
use wiregauge_collector::{Sampler,counters,network_info,capabilities};
fn run()->io::Result<()>{
 let stdin=io::stdin().lock();let mut stdout=io::BufWriter::new(io::stdout().lock());let mut sampler=Sampler::default();
 for line in stdin.lines(){
  match line?.as_str(){
   "sample"=>sampler.render(counters()?,Instant::now(),&mut stdout)?,
   "metadata"=>{serde_json::to_writer(&mut stdout,&network_info(counters()?)?)?;writeln!(stdout)?;stdout.flush()?;},
   "capabilities"=>{serde_json::to_writer(&mut stdout,&capabilities())?;writeln!(stdout)?;stdout.flush()?;},
   "quit"=>break,
   _=>return Err(io::Error::new(io::ErrorKind::InvalidInput,"invalid request")),
  }
 }Ok(())
}
fn main(){if let Err(e)=run(){eprintln!("WireGauge collector: {e}");std::process::exit(1)}}
