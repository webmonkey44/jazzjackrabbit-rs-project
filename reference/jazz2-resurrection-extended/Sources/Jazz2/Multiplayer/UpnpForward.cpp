#include "UpnpForward.h"

#if defined(WITH_UPNP)


#include <cctype>
#include <chrono>
#include <cstdio>
#include <cstring>

#if defined(DEATH_TARGET_WINDOWS)
#	include <winsock2.h>
#	include <ws2tcpip.h>
using SocketHandle = SOCKET;
#	define UPNP_INVALID_SOCKET INVALID_SOCKET
#	define UPNP_CLOSE closesocket
#else
#	include <arpa/inet.h>
#	include <netdb.h>
#	include <netinet/in.h>
#	include <sys/socket.h>
#	include <sys/time.h>
#	include <unistd.h>
using SocketHandle = int;
#	define UPNP_INVALID_SOCKET (-1)
#	define UPNP_CLOSE ::close
#endif

using namespace nCine;

namespace Jazz2::Multiplayer
{
	namespace
	{
		constexpr std::uint32_t LeaseSecs = 3600;
		constexpr std::int32_t IoTimeoutMs = 3000;

		const char* const SearchTargets[] = {
			"urn:schemas-upnp-org:device:InternetGatewayDevice:1",
			"urn:schemas-upnp-org:device:InternetGatewayDevice:2",
			"urn:schemas-upnp-org:service:WANIPConnection:1",
			"urn:schemas-upnp-org:service:WANPPPConnection:1",
		};
		const char* const Services[] = {
			"urn:schemas-upnp-org:service:WANIPConnection:2",
			"urn:schemas-upnp-org:service:WANIPConnection:1",
			"urn:schemas-upnp-org:service:WANPPPConnection:1",
		};

		struct Gateway
		{
			sockaddr_in Host;
			std::string ControlPath;
			std::string Service;
			std::string LocalIp;
		};

		void SetTimeout(SocketHandle s, std::int32_t ms)
		{
#if defined(DEATH_TARGET_WINDOWS)
			DWORD t = (DWORD)ms;
			setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, (const char*)&t, sizeof(t));
			setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, (const char*)&t, sizeof(t));
#else
			timeval t;
			t.tv_sec = ms / 1000;
			t.tv_usec = (ms % 1000) * 1000;
			setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &t, sizeof(t));
			setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, &t, sizeof(t));
#endif
		}

		bool EqualsNoCase(const std::string& a, const char* b)
		{
			std::size_t n = std::strlen(b);
			if (a.size() != n) {
				return false;
			}
			for (std::size_t i = 0; i < n; i++) {
				if (std::tolower((unsigned char)a[i]) != std::tolower((unsigned char)b[i])) {
					return false;
				}
			}
			return true;
		}

		std::string Trim(const std::string& s)
		{
			std::size_t b = s.find_first_not_of(" \t\r\n");
			if (b == std::string::npos) {
				return {};
			}
			std::size_t e = s.find_last_not_of(" \t\r\n");
			return s.substr(b, e - b + 1);
		}

		/** Value of an HTTP header (case-insensitive name) */
		bool Header(const std::string& text, const char* name, std::string& value)
		{
			std::size_t pos = 0;
			while (pos < text.size()) {
				std::size_t end = text.find('\n', pos);
				if (end == std::string::npos) {
					end = text.size();
				}
				std::string line = text.substr(pos, end - pos);
				std::size_t colon = line.find(':');
				if (colon != std::string::npos && EqualsNoCase(Trim(line.substr(0, colon)), name)) {
					value = Trim(line.substr(colon + 1));
					return true;
				}
				pos = end + 1;
			}
			return false;
		}

		/** Text between `<name>` (or `<x:name ...>`) and the next closing tag */
		bool Tag(const std::string& xml, const char* name, std::string& value)
		{
			std::size_t from = 0, nameLen = std::strlen(name);
			while ((from = xml.find('<', from)) != std::string::npos) {
				std::size_t close = xml.find('>', from);
				if (close == std::string::npos) {
					return false;
				}
				std::string t = xml.substr(from + 1, close - from - 1);
				std::size_t colon = t.rfind(':');
				std::string local = (colon != std::string::npos ? t.substr(colon + 1) : t);
				local = local.substr(0, local.find_first_of(" \t\r\n/"));
				if (!t.empty() && t[0] != '/' && local.size() == nameLen && local == name) {
					std::size_t end = xml.find("</", close + 1);
					if (end == std::string::npos) {
						return false;
					}
					value = xml.substr(close + 1, end - close - 1);
					return true;
				}
				from = close + 1;
			}
			return false;
		}

		bool ParseUrl(const std::string& url, sockaddr_in& addr, std::string& path)
		{
			if (url.compare(0, 7, "http://") != 0) {
				return false;
			}
			std::string rest = url.substr(7);
			std::size_t slash = rest.find('/');
			std::string hostPort = (slash != std::string::npos ? rest.substr(0, slash) : rest);
			path = (slash != std::string::npos ? rest.substr(slash) : "/");
			std::string host = hostPort, port = "80";
			std::size_t colon = hostPort.rfind(':');
			if (colon != std::string::npos) {
				host = hostPort.substr(0, colon);
				port = hostPort.substr(colon + 1);
			}
			addrinfo hints{}, *res = nullptr;
			hints.ai_family = AF_INET;
			hints.ai_socktype = SOCK_STREAM;
			if (getaddrinfo(host.c_str(), port.c_str(), &hints, &res) != 0 || res == nullptr) {
				return false;
			}
			std::memcpy(&addr, res->ai_addr, sizeof(addr));
			freeaddrinfo(res);
			return true;
		}

		std::string JoinPath(const std::string& base, const std::string& rel)
		{
			if (!rel.empty() && rel[0] == '/') {
				return rel;
			}
			std::size_t i = base.rfind('/');
			return (i != std::string::npos ? base.substr(0, i + 1) : "/") + rel;
		}

		std::string Unchunk(const std::string& s)
		{
			std::string out;
			std::size_t pos = 0;
			while (pos < s.size()) {
				std::size_t eol = s.find("\r\n", pos);
				if (eol == std::string::npos) {
					break;
				}
				std::size_t n = std::strtoul(s.substr(pos, eol - pos).c_str(), nullptr, 16);
				if (n == 0 || eol + 2 + n > s.size()) {
					break;
				}
				out.append(s, eol + 2, n);
				pos = eol + 2 + n;
				if (s.compare(pos, 2, "\r\n") == 0) {
					pos += 2;
				}
			}
			return out;
		}

		/** One HTTP/1.1 request; the body (also of a 500 SOAP fault) and our local IPv4 address on the connection */
		bool Http(const sockaddr_in& host, const char* method, const std::string& path, const std::string& extraHeaders,
			const std::string& body, std::string& respBody, std::string* localIp)
		{
			SocketHandle s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
			if (s == UPNP_INVALID_SOCKET) {
				return false;
			}
			SetTimeout(s, IoTimeoutMs);
			if (connect(s, (const sockaddr*)&host, sizeof(host)) != 0) {
				UPNP_CLOSE(s);
				return false;
			}
			if (localIp != nullptr) {
				sockaddr_in local{};
				socklen_t len = sizeof(local);
				char buf[INET_ADDRSTRLEN] = {};
				if (getsockname(s, (sockaddr*)&local, &len) == 0 && inet_ntop(AF_INET, &local.sin_addr, buf, sizeof(buf)) != nullptr) {
					*localIp = buf;
				}
			}
			char hostStr[INET_ADDRSTRLEN] = {};
			inet_ntop(AF_INET, &host.sin_addr, hostStr, sizeof(hostStr));
			char head[512];
			std::snprintf(head, sizeof(head), "%s %s HTTP/1.1\r\nHost: %s:%u\r\nConnection: close\r\n", method, path.c_str(),
				hostStr, (unsigned)ntohs(host.sin_port));
			std::string req = head;
			req += extraHeaders;
			req += "Content-Length: " + std::to_string(body.size()) + "\r\n\r\n" + body;
			std::size_t sent = 0;
			while (sent < req.size()) {
				int n = send(s, req.data() + sent, (int)(req.size() - sent), 0);
				if (n <= 0) {
					UPNP_CLOSE(s);
					return false;
				}
				sent += (std::size_t)n;
			}
			std::string raw;
			char buf[4096];
			while (raw.size() < (1u << 20)) {
				int n = recv(s, buf, sizeof(buf), 0);
				if (n <= 0) {
					break;
				}
				raw.append(buf, (std::size_t)n);
			}
			UPNP_CLOSE(s);

			std::size_t split = raw.find("\r\n\r\n");
			if (split == std::string::npos) {
				return false;
			}
			std::string headText = raw.substr(0, split), rest = raw.substr(split + 4);
			std::string status = headText.substr(0, headText.find('\r'));
			std::string te;
			respBody = (Header(headText, "transfer-encoding", te) && EqualsNoCase(te, "chunked") ? Unchunk(rest) : rest);
			return (status.find(" 200") != std::string::npos || status.find(" 500") != std::string::npos);
		}

		bool FromLocation(const std::string& location, Gateway& gw)
		{
			sockaddr_in host{};
			std::string path, body, localIp;
			if (!ParseUrl(location, host, path) || !Http(host, "GET", path, {}, {}, body, &localIp) || localIp.empty()) {
				return false;
			}
			std::string base;
			bool hasBase = Tag(body, "URLBase", base);
			base = Trim(base);
			for (const char* want : Services) {
				std::size_t pos = 0;
				while ((pos = body.find("<service>", pos)) != std::string::npos) {
					std::size_t end = body.find("</service>", pos);
					std::string block = body.substr(pos, end == std::string::npos ? std::string::npos : end - pos);
					pos = (end == std::string::npos ? body.size() : end);
					std::string type, control;
					if (!Tag(block, "serviceType", type) || Trim(type) != want || !Tag(block, "controlURL", control)) {
						continue;
					}
					control = Trim(control);
					gw.Host = host;
					if (control.compare(0, 7, "http://") == 0) {
						if (!ParseUrl(control, gw.Host, gw.ControlPath)) {
							return false;
						}
					} else if (hasBase && !base.empty()) {
						std::string basePath;
						if (!ParseUrl(base, gw.Host, basePath)) {
							return false;
						}
						gw.ControlPath = JoinPath(basePath, control);
					} else {
						gw.ControlPath = JoinPath(path, control);
					}
					gw.Service = want;
					gw.LocalIp = localIp;
					return true;
				}
			}
			return false;
		}

		bool Discover(Gateway& gw, const std::atomic<bool>& stop)
		{
			SocketHandle s = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
			if (s == UPNP_INVALID_SOCKET) {
				return false;
			}
			unsigned char ttl = 2;
			setsockopt(s, IPPROTO_IP, IP_MULTICAST_TTL, (const char*)&ttl, sizeof(ttl));
			SetTimeout(s, 200);
			sockaddr_in to{};
			to.sin_family = AF_INET;
			to.sin_port = htons(1900);
			inet_pton(AF_INET, "239.255.255.250", &to.sin_addr);
			for (const char* st : SearchTargets) {
				char msg[256];
				int n = std::snprintf(msg, sizeof(msg), "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nST: %s\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\n\r\n", st);
				sendto(s, msg, n, 0, (const sockaddr*)&to, sizeof(to));
			}
			std::vector<std::string> tried;
			auto end = std::chrono::steady_clock::now() + std::chrono::seconds(3);
			bool found = false;
			char buf[2048];
			while (!found && !stop.load() && std::chrono::steady_clock::now() < end) {
				int n = recv(s, buf, sizeof(buf) - 1, 0);
				if (n <= 0) {
					continue;
				}
				std::string text(buf, (std::size_t)n), location;
				if (!Header(text, "location", location)) {
					continue;
				}
				bool seen = false;
				for (auto& t : tried) {
					seen |= (t == location);
				}
				if (seen) {
					continue;
				}
				tried.push_back(location);
				found = FromLocation(location, gw);
			}
			UPNP_CLOSE(s);
			return found;
		}

		bool Soap(const Gateway& gw, const char* action, const std::string& args, std::string& resp, std::string& error)
		{
			std::string body = "<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" "
				"s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:" + std::string(action) +
				" xmlns:u=\"" + gw.Service + "\">" + args + "</u:" + action + "></s:Body></s:Envelope>\r\n";
			std::string headers = "Content-Type: text/xml; charset=\"utf-8\"\r\nSOAPAction: \"" + gw.Service + "#" + action + "\"\r\n";
			if (!Http(gw.Host, "POST", gw.ControlPath, headers, body, resp, nullptr)) {
				error = "router did not answer";
				return false;
			}
			if (resp.find("Fault>") != std::string::npos) {
				std::string code, desc;
				Tag(resp, "errorCode", code);
				Tag(resp, "errorDescription", desc);
				error = "UPnP error " + Trim(code) + " " + Trim(desc);
				return false;
			}
			return true;
		}

		std::string Arg(const char* name, const std::string& value)
		{
			std::string v;
			for (char c : value) {
				if (c == '&') v += "&amp;"; else if (c == '<') v += "&lt;"; else if (c == '>') v += "&gt;"; else v += c;
			}
			return std::string("<") + name + ">" + v + "</" + name + ">";
		}

		bool AddMapping(const Gateway& gw, UpnpForward::Proto proto, std::uint16_t port, const std::string& desc, std::string& error)
		{
			const char* p = (proto == UpnpForward::Proto::Tcp ? "TCP" : "UDP");
			auto args = [&](std::uint32_t lease) {
				return Arg("NewRemoteHost", {}) + Arg("NewExternalPort", std::to_string(port)) + Arg("NewProtocol", p) +
					Arg("NewInternalPort", std::to_string(port)) + Arg("NewInternalClient", gw.LocalIp) + Arg("NewEnabled", "1") +
					Arg("NewPortMappingDescription", desc) + Arg("NewLeaseDuration", std::to_string(lease));
			};
			std::string resp;
			if (Soap(gw, "AddPortMapping", args(LeaseSecs), resp, error)) {
				return true;
			}
			// Some routers only allow permanent mappings
			return (error.find("error 725") != std::string::npos && Soap(gw, "AddPortMapping", args(0), resp, error));
		}

		void RemoveMapping(const Gateway& gw, UpnpForward::Proto proto, std::uint16_t port)
		{
			std::string resp, error;
			Soap(gw, "DeletePortMapping", Arg("NewRemoteHost", {}) + Arg("NewExternalPort", std::to_string(port)) +
				Arg("NewProtocol", proto == UpnpForward::Proto::Tcp ? "TCP" : "UDP"), resp, error);
		}
	}

	UpnpForward::UpnpForward(std::vector<std::pair<Proto, std::uint16_t>> ports, const char* description)
		: _ports(std::move(ports)), _description(description), _state(State::Searching), _stop(false)
	{
		_thread = Thread(UpnpForward::OnThread, this);
	}

	UpnpForward::~UpnpForward()
	{
		_stop = true;
		_thread.Join();
	}

	std::string UpnpForward::GetInfo() const
	{
		std::unique_lock<std::mutex> l(_infoLock);
		return _info;
	}

	bool UpnpForward::WorthForwarding(std::uint32_t ip)
	{
		std::uint8_t a = std::uint8_t(ip >> 24), b = std::uint8_t(ip >> 16);
		return !(a == 0 || a == 10 || a == 127 || (a == 172 && (b & 0xF0) == 16) || (a == 192 && b == 168) ||
			(a == 169 && b == 254) || (a == 100 && (b & 0xC0) == 64) || a >= 224);
	}

	void UpnpForward::OnThread(void* param)
	{
		static_cast<UpnpForward*>(param)->Run();
	}

	void UpnpForward::Run()
	{
		auto fail = [this](std::string why) {
			{
				std::unique_lock<std::mutex> l(_infoLock);
				_info = std::move(why);
			}
			_state = State::Failed;
		};

		Gateway gw;
		if (!Discover(gw, _stop)) {
			fail("no UPnP router answered");
			return;
		}

		auto mapAll = [&](std::string& error) {
			for (auto& [proto, port] : _ports) {
				if (!AddMapping(gw, proto, port, _description, error)) {
					return false;
				}
			}
			return true;
		};

		std::string error;
		if (!mapAll(error)) {
			fail(error);
			return;
		}

		std::string resp, ip, soapError;
		if (Soap(gw, "GetExternalIPAddress", {}, resp, soapError) && Tag(resp, "NewExternalIPAddress", ip)) {
			std::unique_lock<std::mutex> l(_infoLock);
			_info = Trim(ip);
		}
		_state = State::Open;

		// Renew at half the lease; the stop flag is checked every 200 ms
		auto renew = std::chrono::steady_clock::now() + std::chrono::seconds(LeaseSecs / 2);
		while (!_stop.load()) {
			Thread::Sleep(200);
			if (std::chrono::steady_clock::now() >= renew) {
				std::string e;
				mapAll(e);
				renew = std::chrono::steady_clock::now() + std::chrono::seconds(LeaseSecs / 2);
			}
		}
		for (auto& [proto, port] : _ports) {
			RemoveMapping(gw, proto, port);
		}
	}
}

#endif
