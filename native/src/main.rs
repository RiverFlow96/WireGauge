//! Unprivileged persistent Linux counter sampler. No networking, dependencies or secrets.
use std::{collections::BTreeMap, fs, io::{self, BufRead, Write}, time::Instant};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counts { rx:u64, tx:u64, rx_packets:u64, tx_packets:u64, errors:u64, dropped:u64 }
type Snapshot = BTreeMap<String, Counts>;
fn parse(input:&str) -> Snapshot {
    input.lines().skip(2).filter_map(|line| {
        let (name, raw)=line.rsplit_once(':')?;
        let name=name.trim();
        if name.is_empty() || name.len()>64 || name.contains('/') {return None}
        let v=raw.split_whitespace().map(str::parse::<u64>).collect::<Result<Vec<_>,_>>().ok()?;
        if v.len()<16 {return None}
        Some((name.to_string(),Counts{rx:v[0],tx:v[8],rx_packets:v[1],tx_packets:v[9],
            errors:v[2].saturating_add(v[10]),dropped:v[3].saturating_add(v[11])}))
    }).collect()
}
fn delta(old:Counts,new:Counts)->(u64,u64) { (new.rx.saturating_sub(old.rx),new.tx.saturating_sub(old.tx)) }
#[derive(Default)]
struct Sampler { prev:Snapshot, last:Option<Instant> }
impl Sampler {
    fn render(&mut self, current:Snapshot, now:Instant, out:&mut impl Write)->io::Result<()> {
        let elapsed=self.last.map(|t|now.saturating_duration_since(t).as_nanos()).unwrap_or(0);
        writeln!(out,"WG1\t{elapsed}")?;
        for (name,c) in &current {
            let d=self.prev.get(name).map(|old|delta(*old,*c));
            let name=name.as_bytes().iter().map(|b|format!("{b:02x}")).collect::<String>();
            let (rx,tx)=match d { Some((rx,tx)) if elapsed>0 => (rx.to_string(),tx.to_string()), _ => ("-".into(),"-".into()) };
            writeln!(out,"{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{rx}\t{tx}",c.rx,c.tx,c.rx_packets,c.tx_packets,c.errors,c.dropped)?;
        }
        writeln!(out,"END")?;
        out.flush()?;
        self.prev=current; self.last=Some(now); Ok(())
    }
}
fn run()->io::Result<()> {
    let stdin=io::stdin().lock(); let mut stdout=io::BufWriter::new(io::stdout().lock());
    let mut sampler=Sampler::default();
    for line in stdin.lines() {
        match line?.as_str() {
            "sample" => {
                let current=parse(&fs::read_to_string("/proc/net/dev")?);
                if current.is_empty() {return Err(io::Error::new(io::ErrorKind::InvalidData,"no valid counters"))}
                sampler.render(current,Instant::now(),&mut stdout)?;
            },
            "quit"=>break,
            _=>return Err(io::Error::new(io::ErrorKind::InvalidInput,"invalid request"))
        }
    } Ok(())
}
fn main() {if let Err(e)=run(){eprintln!("WireGauge collector: {e}");std::process::exit(1)}}
#[cfg(test)]
mod tests {
    use super::*;use std::time::Duration;
    fn fixture(rx:u64,tx:u64)->Snapshot {parse(&format!("h\nh\n eth0: {rx} 10 2 3 0 0 0 0 {tx} 20 4 5 0 0 0 0\n bad: no\n"))}
    #[test] fn parsing(){let s=fixture(123,456);assert_eq!(s.len(),1);assert_eq!(s["eth0"],Counts{rx:123,tx:456,rx_packets:10,tx_packets:20,errors:6,dropped:8});}
    #[test] fn reset(){assert_eq!(delta(fixture(100,200)["eth0"],fixture(1,300)["eth0"]),(0,100))}
    #[test] fn baseline_then_delta_then_disappearance(){
        let mut s=Sampler::default();let t=Instant::now(); let mut out=vec![];
        s.render(fixture(100,200),t,&mut out).unwrap();assert!(String::from_utf8_lossy(&out).contains("\t-\t-\nEND"));
        out.clear();s.render(fixture(120,245),t+Duration::from_secs(2),&mut out).unwrap();assert!(String::from_utf8_lossy(&out).contains("\t20\t45\nEND"));
        out.clear();s.render(Snapshot::new(),t+Duration::from_secs(3),&mut out).unwrap();
        out.clear();s.render(fixture(130,250),t+Duration::from_secs(4),&mut out).unwrap();assert!(String::from_utf8_lossy(&out).contains("\t-\t-\nEND"));
    }
}
