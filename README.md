# xdp-veth-toy

A minimal eBPF XDP program written in Rust using Aya that counts UDP packets and drops traffic on port 9999 over a virtual Ethernet (`veth`) pair across network namespaces.

---

## What It Does

The eBPF program attaches to the ingress of a virtual network interface (`veth_b`) using generic XDP (`SKB_MODE`). For incoming traffic:
- **Counts** packets into an eBPF `PerCpuArray`:
  - `udp_total`: Total UDP packets received.
  - `udp_9000`: UDP packets destined for port 9000.
  - `dropped_9999`: UDP packets destined for port 9999.
  - `not_udp`: Non-IPv4 or non-UDP packets (e.g. ARP, ICMP, IPv6 control traffic). Note that this counter varies between runs (typically 8 or 9) depending on background ARP and IPv6 neighbor discovery; the assertion checks `>= 2` for this reason.
  - `malformed`: Truncated headers or an invalid IPv4 header length; packets are passed.
- **Drops** packets destined for UDP port **9999** (`XDP_DROP`).
- **Passes** all other packets (`XDP_PASS`), including port 9000 and control protocols like ARP and ICMP ping.

An independent Python UDP sink running in the receiving namespace verifies that port 9000 receives all sent packets while port 9999 receives none.

---

## Prerequisites

This project is intended to run from a clean Linux machine with one command. It was tested on a single machine running WSL2 Ubuntu 24.04 with Linux kernel 6.18.58.1-microsoft-standard-WSL2.

Requirements:
- Linux kernel with BPF, XDP, `veth`, and network namespace (`CONFIG_NET_NS`, `CONFIG_VETH`) support.
- Passwordless `sudo` (e.g. `sudo -n true` succeeds) for creating network namespaces and attaching XDP programs.
- Standard tools: `iproute2` (`ip netns`, `ip link`), `python3`.
- Rust toolchain: `rustup` with the nightly toolchain and `rust-src` component:
  ```bash
  rustup toolchain install nightly --component rust-src
  ```
- eBPF linker: `bpf-linker`:
  ```bash
  cargo install cargo-binstall
  cargo binstall bpf-linker
  # Alternatively, build from source: cargo install bpf-linker
  ```
- Note on `clang`/LLVM: Testing on this machine confirmed that `clang` is **not required** (neither `clang` nor `clang++` is installed; Aya compiles via rustc's `bpfel` target and links with `bpf-linker`).

---

## How to Run It With One Command

Run the automated end-to-end verification script from the repository root:

```bash
./scripts/demo.sh
```

The script:
1. Compiles both the userspace loader and the eBPF kernel program.
2. Creates isolated network namespaces `svm_a` (`10.99.0.1/24`) and `svm_b` (`10.99.0.2/24`) connected by a `veth` pair (`veth_a` <-> `veth_b`).
3. Starts the independent Python UDP sink on ports 9000 and 9999 in `svm_b`.
4. Starts the userspace loader attaching the XDP program to `veth_b`.
5. Transmits 5 UDP packets to port 9000, 3 UDP packets to port 9999, and 2 ICMP pings from `svm_a`.
6. Asserts exact agreement between internal eBPF counters and the external sink view.
7. Automatically cleans up namespaces and virtual interfaces upon exit (via bash `trap`).

---

## What I Observed

Real output from running `./scripts/demo.sh`:

```text
[1/7] Building loader and eBPF...
    Finished `release` profile [optimized] target(s) in 2.88s
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.09s
[2/7] Setting up namespaces and veth pair...
[3/7] Starting UDP sink in svm_b...
[4/7] Starting XDP loader in svm_b...
[5/7] Sending packets from svm_a to svm_b...
[6/7] Waiting for loader and sink...
Attached XDP program to veth_b in SKB mode, capturing for 6s...
STATS udp_total=8 udp_9000=5 dropped_9999=3 not_udp=9 malformed=0
RECEIVED port=9000 count=5
RECEIVED port=9999 count=0
[7/7] Validating assertions...
PASS
```

Key observations:
1. **Independent Verification:** The external sink in `svm_b` recorded exactly 5 packets on port 9000 and 0 packets on port 9999. In generic SKB mode, the packet drop occurs early in the receive path before IP/UDP protocol stack processing and before socket buffer queues, but after the kernel has allocated the initial `sk_buff`.
2. **Control Protocol Transparency:** The `not_udp` counter registered 8 to 9 packets (ICMP echo requests/replies, ARP queries/replies, and link-local multicast). Because these returned `XDP_PASS`, ARP resolution and ping succeeded transparently.
3. **Assertion Bite Test:** Intentionally mutating the expected port 9000 count in `scripts/demo.sh` immediately failed the run with `ASSERTION FAILED: udp_9000 expected 6, found 5`. Verification after the bite test confirmed that the bash cleanup trap removed all namespaces and virtual devices.

---

## How It Works

### File Map

```text
.
├── Cargo.lock                      # Pinned workspace dependency versions
├── Cargo.toml                      # Workspace manifest
├── rustfmt.toml                    # Formatting configuration
├── scripts/
│   ├── demo.sh                     # One-command automated reproduction
│   └── udp_sink.py                 # Independent socket sink counting received packets
├── xdp-veth-toy/                   # Userspace loader crate
│   ├── build.rs                    # Invokes aya-build to compile eBPF
│   ├── Cargo.toml
│   └── src/main.rs                 # Attaches XDP program, sleeps, reads PerCpuArray
├── xdp-veth-toy-common/            # Pure logic crate (shared between kernel & userspace)
│   ├── Cargo.toml
│   └── src/lib.rs                  # decide_packet pure function, counter constants, unit tests
└── xdp-veth-toy-ebpf/              # eBPF kernel program crate
    ├── build.rs                    # Rebuild trigger on bpf-linker change
    ├── Cargo.toml
    └── src/main.rs                 # Header parsing, bounds checks, map updates, action return
```

### Parse Chain & Bounds Checking

The eBPF verifier requires proving that every memory access falls strictly within packet boundaries `[ctx.data(), ctx.data_end()]`:

1. **Ethernet Header (`EthHdr`):** Starts at `offset = 0`. Length is 14 bytes.
   - Verify `start + 0 + 14 <= end`.
   - Inspect `eth.ether_type`. If not `EtherType::Ipv4`, count as `not_udp` and `XDP_PASS`.
2. **IPv4 Header (`Ipv4Hdr`):** Starts at `offset = EthHdr::LEN` (14 bytes).
   - Verify `start + 14 + 20 <= end`.
   - Read `ihl()` (Internet Header Length in bytes, minimum 20 bytes).
   - Inspect `ip.proto`. If not UDP (`IpProto::Udp = 17`), count as `not_udp` and `XDP_PASS`.
3. **UDP Header (`UdpHdr`):** Starts at `offset = EthHdr::LEN + ihl`.
   - Verify `start + offset + 8 <= end`.
   - Read destination port `u16::from_be_bytes(udp.dst)`.
4. **Decision:** Evaluated by `decide_packet(is_ipv4, is_udp, Some(dst_port))`.
   - Increments `COUNTERS` in `PerCpuArray`.
   - Returns `XDP_DROP` if destination port is 9999, else `XDP_PASS`.

### Why Generic Mode (SKB Mode)

Generic mode does not depend on driver support, so it is the safe and universal choice for a `veth` pair. Native (driver) mode was not tested here and I did not verify what veth needs for it; this is an open question.

---

## Limits

- **Generic SKB Mode Execution:** Generic (SKB) mode runs early in the kernel receive path before IP/UDP protocol processing and before the socket layer, but *after* the kernel has already allocated the `sk_buff`. Dropping packets here prevents socket buffer queuing, but does not prevent initial skb allocation. Native driver and zero-copy hardware offload modes are not tested here.
- **Virtual Cable, Not Physical NIC:** Testing over a `veth` pair validates protocol parsing and filtering logic correctness in isolated namespaces, without asserting hardware line-rate throughput.
- **Codebase Size Budget:** Total Rust line count is 360 lines (including 80 lines of unit tests and 44 lines of build scripts), slightly above the ~300 line target for the core logic, while keeping every individual function under 35 lines.
- **Single-Machine Testing:** This program has only been verified on the test machine described under Prerequisites.
- **Malformed Packet Coverage:** The demo does not send truncated or malformed packets, so the `malformed` counter is not exercised by `scripts/demo.sh`.

---

## Open Questions

- **Native XDP on veth:** Native (driver) mode was not tested here and I did not verify what veth needs for it; this is an open question.
- **Atomic vs PerCpu Maps:** `PerCpuArray` avoids atomic contention across CPU cores in the fast path. When summing counters in userspace, reading per-CPU values during heavy packet churn can exhibit slight skew across cores; for small toy counters this is negligible, but high-throughput systems often require epoch synchronization.

---

## How this was made

I did not type this code myself. I chose the assignment (week 4 of the SVM Engineering course) and the design goals; a coding agent running on Gemini in Antigravity wrote the Rust code and the scripts; Claude (by Anthropic) wrote the task description and reviewed the results. Review found real mistakes that were fixed before publishing, for example a counter (`malformed`) that the first version never incremented, and a claim about native XDP on veth that I had not verified. The demo scripts were run on my own machine (WSL2); the outputs in this README are from those runs. I will explain the design and the results in the review.
