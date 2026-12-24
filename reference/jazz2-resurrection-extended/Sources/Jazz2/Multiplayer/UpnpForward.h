#pragma once

#include <CommonBase.h>

#if defined(WITH_MULTIPLAYER) || defined(DOXYGEN_GENERATING_OUTPUT)

#if defined(WITH_ONLINE_MULTIPLAYER) && defined(WITH_THREADS) && !defined(DEATH_TARGET_EMSCRIPTEN) && \
	(defined(DEATH_TARGET_WINDOWS) || defined(DEATH_TARGET_UNIX) || defined(DEATH_TARGET_APPLE)) && \
	!defined(DEATH_TARGET_CONSTRAINED_MEMORY)
#	define WITH_UPNP
#endif

#if defined(WITH_UPNP) || defined(DOXYGEN_GENERATING_OUTPUT)

#include "../../nCine/Threading/Thread.h"

#include <atomic>
#include <cstdint>
#include <mutex>
#include <string>
#include <vector>

namespace Jazz2::Multiplayer
{
	/**
		@brief Extended: UPnP port forwarding on the home router (IGD: WANIPConnection / WANPPPConnection)

		Finds the router with SSDP, reads its description over HTTP and adds the mappings with SOAP calls, all on
		a background thread, so a slow or silent router never stalls the game. The mappings are renewed before
		their lease runs out and removed again when the object is destroyed. Nothing depends on it: without a
		router, or with UPnP turned off there, the server or client runs as before. The same logic as the Rust
		port's `jj2net::upnp`.
	*/
	class UpnpForward
	{
	public:
		enum class Proto : std::uint8_t { Tcp, Udp };
		enum class State : std::uint8_t { Searching, Open, Failed };

		/** @brief Starts discovery and maps every port (same external and internal number) */
		UpnpForward(std::vector<std::pair<Proto, std::uint16_t>> ports, const char* description);
		~UpnpForward();

		UpnpForward(const UpnpForward&) = delete;
		UpnpForward& operator=(const UpnpForward&) = delete;

		/** @brief What has happened so far */
		State GetState() const { return _state.load(); }
		/** @brief The router's public address once open (may be empty), or why it failed */
		std::string GetInfo() const;

		/** @brief Whether a mapping helps when talking to an IPv4 peer: only internet addresses, not LAN or loopback */
		static bool WorthForwarding(std::uint32_t ipv4HostOrder);

	private:
		std::vector<std::pair<Proto, std::uint16_t>> _ports;
		std::string _description;
		std::atomic<State> _state;
		std::atomic<bool> _stop;
		mutable std::mutex _infoLock;
		std::string _info;
		nCine::Thread _thread;

		static void OnThread(void* param);
		void Run();
	};
}

#endif
#endif
