#!/usr/bin/env python3
"""A fake UPnP router (IGD) for testing port forwarding without touching a real one. Run it inside a private
network namespace (unshare -rn) so nothing reaches the LAN:

    unshare -rn sh -c 'ip link set lo up multicast on; ip route add 239.0.0.0/8 dev lo;
                       python3 tools/fake_igd.py LOG & sleep 0.5; <program under test>'

Answers SSDP searches on 239.255.255.250:1900, serves a description with a WANIPConnection:1 service (relative
control URL, chunked replies) and answers AddPortMapping (refusing non-zero leases with 725 when --permanent-only),
DeletePortMapping and GetExternalIPAddress. Every SOAP call is appended to LOG as "Action PROTO PORT CLIENT LEASE".
"""
import re, socket, struct, sys, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = sys.argv[1]
PERMANENT_ONLY = "--permanent-only" in sys.argv
HTTP_PORT = 5431

DESC = """<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device>
<deviceType>urn:schemas-upnp-org:device:InternetGatewayDevice:1</deviceType><deviceList><device><deviceList><device>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>
<controlURL>ctl/IPConn</controlURL></service></serviceList></device></deviceList></device></deviceList></device></root>"""


def field(body, name):
    m = re.search(r"<%s>(.*?)</%s>" % (name, name), body, re.S)
    return m.group(1) if m else ""


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def reply(self, code, body):
        data = body.encode()
        self.send_response(code)
        self.send_header("Content-Type", "text/xml")
        self.send_header("Transfer-Encoding", "chunked")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(b"%x\r\n%s\r\n0\r\n\r\n" % (len(data), data))

    def do_GET(self):
        self.reply(200, DESC) if self.path == "/desc.xml" else self.reply(404, "")

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        action = self.headers.get("SOAPAction", "").strip('"').split("#")[-1]
        if self.path != "/ctl/IPConn":
            return self.reply(404, "")
        lease = field(body, "NewLeaseDuration")
        if action == "AddPortMapping" and PERMANENT_ONLY and lease not in ("", "0"):
            line = "refused-lease %s" % lease
            code, out = 500, "<s:Envelope><s:Body><s:Fault><detail><UPnPError><errorCode>725</errorCode><errorDescription>OnlyPermanentLeasesSupported</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>"
        else:
            line = " ".join([action, field(body, "NewProtocol"), field(body, "NewExternalPort"),
                             field(body, "NewInternalClient"), lease]).rstrip()
            code = 200
            out = "<s:Envelope><s:Body><u:%sResponse><NewExternalIPAddress>203.0.113.7</NewExternalIPAddress></u:%sResponse></s:Body></s:Envelope>" % (action, action)
        with open(LOG, "a") as f:
            f.write(line + "\n")
        self.reply(code, out)

    def log_message(self, *a):
        pass


def ssdp():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("", 1900))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP,
                 struct.pack("4s4s", socket.inet_aton("239.255.255.250"), socket.inet_aton("127.0.0.1")))
    while True:
        data, peer = s.recvfrom(2048)
        if data.startswith(b"M-SEARCH"):
            st = re.search(rb"ST: *(\S+)", data)
            s.sendto(b"HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=120\r\nST: %s\r\nLOCATION: http://127.0.0.1:%d/desc.xml\r\n\r\n"
                     % (st.group(1) if st else b"upnp:rootdevice", HTTP_PORT), peer)


threading.Thread(target=ssdp, daemon=True).start()
ThreadingHTTPServer(("127.0.0.1", HTTP_PORT), Handler).serve_forever()
