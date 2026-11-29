#![no_std]
#![no_main]

use aya_ebpf::{
    bindings::xdp_action,
    macros::{map, xdp},
    maps::PerCpuArray,
    programs::XdpContext,
};
use network_types::{
    eth::{EthHdr, EtherType},
    ip::{IpProto, Ipv4Hdr},
    udp::UdpHdr,
};
use xdp_veth_toy_common::{ACTION_DROP, Decision, NUM_COUNTERS, decide_packet};

#[map]
static COUNTERS: PerCpuArray<u64> = PerCpuArray::with_max_entries(NUM_COUNTERS, 0);

#[inline(always)]
fn ptr_at<T>(ctx: &XdpContext, offset: usize) -> Result<*const T, ()> {
    let start = ctx.data();
    let end = ctx.data_end();
    let len = core::mem::size_of::<T>();

    if start + offset + len > end {
        return Err(());
    }

    Ok((start + offset) as *const T)
}

#[inline(always)]
fn inc_counter(index: u32) {
    if let Some(val) = COUNTERS.get_ptr_mut(index) {
        unsafe { *val += 1 };
    }
}

#[inline(always)]
fn apply_decision(decision: Decision) -> u32 {
    inc_counter(decision.primary_counter);
    if let Some(sec) = decision.secondary_counter {
        inc_counter(sec);
    }
    match decision.action {
        ACTION_DROP => xdp_action::XDP_DROP,
        _ => xdp_action::XDP_PASS,
    }
}

#[xdp]
pub fn xdp_veth_toy(ctx: XdpContext) -> u32 {
    match try_xdp_veth_toy(ctx) {
        Ok(ret) => ret,
        Err(_) => apply_decision(decide_packet(true, true, None)),
    }
}

fn try_xdp_veth_toy(ctx: XdpContext) -> Result<u32, ()> {
    let eth = unsafe { &*ptr_at::<EthHdr>(&ctx, 0)? };

    if eth.ether_type != (EtherType::Ipv4 as u16) {
        let dec = decide_packet(false, false, None);
        return Ok(apply_decision(dec));
    }

    let ip = unsafe { &*ptr_at::<Ipv4Hdr>(&ctx, EthHdr::LEN)? };
    let ihl = ip.ihl() as usize;
    if ihl < Ipv4Hdr::LEN {
        let dec = decide_packet(true, true, None);
        return Ok(apply_decision(dec));
    }

    let is_udp = ip.proto == (IpProto::Udp as u8);
    if !is_udp {
        let dec = decide_packet(true, false, None);
        return Ok(apply_decision(dec));
    }

    let udp_offset = EthHdr::LEN + ihl;
    let udp = unsafe { &*ptr_at::<UdpHdr>(&ctx, udp_offset)? };
    let dst_port = u16::from_be_bytes(udp.dst);

    let dec = decide_packet(true, true, Some(dst_port));
    Ok(apply_decision(dec))
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[unsafe(link_section = "license")]
#[unsafe(no_mangle)]
static LICENSE: [u8; 13] = *b"Dual MIT/GPL\0";
