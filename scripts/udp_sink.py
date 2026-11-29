#!/usr/bin/env python3
import argparse
import select
import signal
import socket
import sys
import time

RUNNING = True


def handle_signal(_signum, _frame):
    global RUNNING
    RUNNING = False


def main():
    parser = argparse.ArgumentParser(description="UDP sink counting packets on ports 9000 and 9999")
    parser.add_argument("--duration", type=float, default=8.0, help="Listen duration in seconds")
    parser.add_argument("--bind", type=str, default="0.0.0.0", help="Bind IP address")
    args = parser.parse_args()

    signal.signal(signal.SIGINT, handle_signal)
    signal.signal(signal.SIGTERM, handle_signal)

    s9000 = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s9000.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s9000.bind((args.bind, 9000))

    s9999 = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s9999.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s9999.bind((args.bind, 9999))

    sockets = [s9000, s9999]
    count_9000 = 0
    count_9999 = 0

    deadline = time.time() + args.duration

    while RUNNING:
        remaining = deadline - time.time()
        if remaining <= 0:
            break
        timeout = min(remaining, 0.2)
        readable, _, _ = select.select(sockets, [], [], timeout)
        for s in readable:
            data, _ = s.recvfrom(4096)
            if s is s9000:
                count_9000 += 1
            elif s is s9999:
                count_9999 += 1

    s9000.close()
    s9999.close()

    print(f"RECEIVED port=9000 count={count_9000}", flush=True)
    print(f"RECEIVED port=9999 count={count_9999}", flush=True)


if __name__ == "__main__":
    main()
