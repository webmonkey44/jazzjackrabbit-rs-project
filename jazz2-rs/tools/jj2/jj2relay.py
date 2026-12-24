#!/usr/bin/env python3
"""Logging TCP+UDP relay for JJ2 / JJ2+ captures (std only).

    jj2relay.py --listen 20052 --server 127.0.0.1:10052 --log capture.jsonl

Clients connect to the relay's port (TCP and UDP, the same number, as JJ2 uses one port for both). Every TCP
packet (split by the length byte) and every UDP datagram is logged as one JSON line:
    {"t": seconds, "c": client#, "dir": "c2s"|"s2c", "proto": "tcp"|"udp", "hex": "..."}
The client's UDP port in the TCP join request (0x0F) is rewritten to a relay socket for that client, so the
server's UDP to the client also passes through the relay.
"""
import argparse, json, selectors, socket, struct, sys, time

T0 = time.time()


class Log:
    def __init__(self, path):
        self.f = open(path, "a", buffering=1)

    def __call__(self, c, d, proto, data, note=None):
        rec = {"t": round(time.time() - T0, 4), "c": c, "dir": d, "proto": proto, "hex": data.hex()}
        if note:
            rec["note"] = note
        self.f.write(json.dumps(rec) + "\n")


class Client:
    def __init__(self, n):
        self.n = n
        self.tcp_c = None  # socket to the game client
        self.tcp_s = None  # socket to the server
        self.buf = {"c2s": b"", "s2c": b""}
        self.udp = None  # relay socket talking to the server for this client
        self.udp_peer = None  # the client's UDP address


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--listen", type=int, default=20052)
    ap.add_argument("--bind", default="127.0.0.1")
    ap.add_argument("--server", default="127.0.0.1:10052")
    ap.add_argument("--log", required=True)
    a = ap.parse_args()
    host, port = a.server.rsplit(":", 1)
    server = (host, int(port))
    log = Log(a.log)
    sel = selectors.DefaultSelector()

    lt = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    lt.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    lt.bind((a.bind, a.listen))
    lt.listen(16)
    lu = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    lu.bind((a.bind, a.listen))
    sel.register(lt, selectors.EVENT_READ, ("accept", None))
    sel.register(lu, selectors.EVENT_READ, ("udp_in", None))

    clients = []
    by_udp_peer = {}  # client UDP address -> Client
    by_port = {}  # client UDP port announced in 0x0F -> Client
    log(0, "note", "none", b"", f"relay {a.bind}:{a.listen} -> {server[0]}:{server[1]}")

    def client_for_udp(peer):
        cl = by_udp_peer.get(peer) or by_port.get(peer[1])
        if cl is None:
            # UDP before (or without) a TCP join: server-list ping/query from this address
            cl = Client(len(clients) + 1)
            clients.append(cl)
        if cl.udp is None:
            cl.udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            cl.udp.bind((a.bind, 0))
            sel.register(cl.udp, selectors.EVENT_READ, ("udp_srv", cl))
        cl.udp_peer = peer
        by_udp_peer[peer] = cl
        return cl

    def tcp_packets(cl, d, data):
        """Split the TCP stream into JJ2 packets ([len][id]...; len counts the whole packet; JJ2+ long form
        [0][u16 len][id]..., len counting what follows the 3 header bytes)."""
        cl.buf[d] += data
        out = []
        b = cl.buf[d]
        while b:
            n = b[0]
            if n == 0:
                # JJ2+ long form: [0][u16 length of what follows the 3-byte header][id]...
                if len(b) < 3:
                    break
                n = 3 + struct.unpack_from("<H", b, 1)[0]
            if len(b) < n:
                break
            out.append((b[:n], None))
            b = b[n:]
        cl.buf[d] = b
        return out

    while True:
        for key, _ in sel.select():
            kind, cl = key.data
            s = key.fileobj
            if kind == "accept":
                c, addr = s.accept()
                cl = Client(len(clients) + 1)
                clients.append(cl)
                srv = socket.create_connection(server)
                cl.tcp_c, cl.tcp_s = c, srv
                sel.register(c, selectors.EVENT_READ, ("tcp_c", cl))
                sel.register(srv, selectors.EVENT_READ, ("tcp_s", cl))
                log(cl.n, "note", "tcp", b"", f"connect from {addr[0]}:{addr[1]}")
            elif kind in ("tcp_c", "tcp_s"):
                d = "c2s" if kind == "tcp_c" else "s2c"
                try:
                    data = s.recv(65536)
                except OSError:
                    data = b""
                if not data:
                    log(cl.n, "note", "tcp", b"", f"{d} closed")
                    for x in (cl.tcp_c, cl.tcp_s):
                        try:
                            sel.unregister(x)
                        except Exception:
                            pass
                        x.close()
                    continue
                for pkt, note in tcp_packets(cl, d, data):
                    orig = pkt
                    if d == "c2s" and len(pkt) >= 4 and pkt[0] == 9 and pkt[1] == 0x0F:
                        cport = struct.unpack_from("<H", pkt, 2)[0]
                        by_port[cport] = cl
                        if cport:
                            if cl.udp is None:
                                cl.udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
                                cl.udp.bind((a.bind, 0))
                                sel.register(cl.udp, selectors.EVENT_READ, ("udp_srv", cl))
                            if cl.udp_peer is None:
                                cl.udp_peer = (a.bind, cport)
                                by_udp_peer[cl.udp_peer] = cl
                            rport = cl.udp.getsockname()[1]
                            pkt = pkt[:2] + struct.pack("<H", rport) + pkt[4:]
                            note = f"udp port {cport} -> relay {rport}"
                    log(cl.n, d, "tcp", orig, note)
                    (cl.tcp_s if d == "c2s" else cl.tcp_c).sendall(pkt)
            elif kind == "udp_in":
                data, peer = s.recvfrom(65536)
                cl = client_for_udp(peer)
                log(cl.n, "c2s", "udp", data)
                cl.udp.sendto(data, server)
            elif kind == "udp_srv":
                data, peer = s.recvfrom(65536)
                log(cl.n, "s2c", "udp", data)
                if cl.udp_peer:
                    lu.sendto(data, cl.udp_peer)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(0)
