use std::{thread::sleep, time::Duration};

use anyhow::Context as _;
use aya::{
    maps::PerCpuArray,
    programs::{Xdp, XdpMode},
};
use clap::Parser;
use xdp_veth_toy_common::{
    COUNTER_DROPPED_9999, COUNTER_MALFORMED, COUNTER_NOT_UDP, COUNTER_UDP_PORT_9000,
    COUNTER_UDP_TOTAL, NUM_COUNTERS, Stats,
};

#[derive(Debug, Parser)]
struct Opt {
    #[clap(short, long, default_value = "veth_b")]
    iface: String,

    #[clap(short, long, default_value_t = 5)]
    seconds: u64,
}

fn bump_memlock_rlimit() {
    let rlim = libc::rlimit {
        rlim_cur: libc::RLIM_INFINITY,
        rlim_max: libc::RLIM_INFINITY,
    };
    // Modern kernels (5.11+) use memcg-based accounting for BPF maps; RLIMIT_MEMLOCK
    // failure is safely ignored here for backward compatibility with older kernels.
    let _ = unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &rlim) };
}

fn collect_stats(ebpf: &aya::Ebpf) -> anyhow::Result<Stats> {
    let map = ebpf.map("COUNTERS").context("missing COUNTERS map")?;
    let counters: PerCpuArray<_, u64> = PerCpuArray::try_from(map)?;
    let mut sums = [0u64; NUM_COUNTERS as usize];
    for (i, sum) in sums.iter_mut().enumerate() {
        let vals = counters.get(&(i as u32), 0)?;
        *sum = vals.iter().sum();
    }
    Ok(Stats {
        udp_total: sums[COUNTER_UDP_TOTAL as usize],
        udp_9000: sums[COUNTER_UDP_PORT_9000 as usize],
        dropped_9999: sums[COUNTER_DROPPED_9999 as usize],
        not_udp: sums[COUNTER_NOT_UDP as usize],
        malformed: sums[COUNTER_MALFORMED as usize],
    })
}

fn main() -> anyhow::Result<()> {
    let opt = Opt::parse();
    bump_memlock_rlimit();

    let mut ebpf = aya::Ebpf::load(aya::include_bytes_aligned!(concat!(
        env!("OUT_DIR"),
        "/xdp-veth-toy"
    )))?;

    let program: &mut Xdp = ebpf
        .program_mut("xdp_veth_toy")
        .context("program xdp_veth_toy not found")?
        .try_into()?;
    program.load()?;
    program
        .attach(&opt.iface, XdpMode::Skb)
        .context("failed to attach XDP program in SKB mode")?;

    println!(
        "Attached XDP program to {} in SKB mode, capturing for {}s...",
        opt.iface, opt.seconds
    );

    sleep(Duration::from_secs(opt.seconds));

    let stats = collect_stats(&ebpf)?;
    println!("{}", stats.format_line());

    Ok(())
}
