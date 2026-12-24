// jjadmin live panel: polls /api/live/NAME every 2 s and sends console commands.
// Player names come from strangers: everything is put in with textContent, never as HTML.
(function () {
	"use strict";
	var root = document.getElementById("live");
	if (!root) return;
	var name = root.dataset.name, csrf = root.dataset.csrf;
	var paused = false;

	function el(tag, text, cls) {
		var e = document.createElement(tag);
		if (text !== undefined && text !== null) e.textContent = String(text);
		if (cls) e.className = cls;
		return e;
	}
	function btn(label, fn, title) {
		var b = el("button", label);
		b.type = "button";
		if (title) b.title = title;
		b.addEventListener("click", fn);
		return b;
	}
	function fmtBytes(n) {
		return n >= 1024 ? (n / 1024).toFixed(1) + " KB/s" : n + " B/s";
	}
	function fmtSecs(s) {
		if (s < 0) return "-";
		var m = Math.floor(s / 60);
		return m + ":" + String(s % 60).padStart(2, "0");
	}

	// Console: built once, so typing is not lost when the tables refresh
	var out = el("pre", "");
	out.style.maxHeight = "260px";
	function send(line, confirmText) {
		if (confirmText && !window.confirm(confirmText)) return;
		var body = new URLSearchParams();
		body.set("csrf", csrf);
		body.set("line", line);
		out.textContent += "> " + line + "\n";
		fetch("/s/" + encodeURIComponent(name) + "/cmd", { method: "POST", body: body, credentials: "same-origin" })
			.then(function (r) { return r.text(); })
			.then(function (t) {
				out.textContent += (t || "(no reply in the log)") + "\n";
				out.scrollTop = out.scrollHeight;
				setTimeout(poll, 300);
			});
	}
	function who(p) {
		return p.index >= 0 ? "#" + p.index : p.name;
	}

	var state = el("div");
	var players = el("div");
	var bans = el("div");
	var controls = el("fieldset");
	controls.appendChild(el("legend", "Control"));

	function row(labelText, input, buttonLabel, make, confirmText) {
		var l = el("label", labelText + " ");
		l.appendChild(input);
		l.appendChild(btn(buttonLabel, function () {
			var v = input.value.trim();
			if (v === "" && input.tagName !== "SELECT") return;
			send(make(v), confirmText ? confirmText(v) : null);
			if (input.tagName === "INPUT") input.value = "";
		}));
		controls.appendChild(l);
	}
	function text(ph) { var i = el("input"); i.type = "text"; i.placeholder = ph || ""; return i; }
	function select(opts) {
		var s = el("select");
		opts.forEach(function (o) { var x = el("option", o); x.value = o; s.appendChild(x); });
		return s;
	}

	var quick = el("p");
	quick.appendChild(btn("Next level", function () { send("/next", "Load the next level now?"); }, "/next"));
	quick.appendChild(btn("Start round now", function () { send("/skip"); }, "/skip: end the pre-game wait"));
	quick.appendChild(btn("Balance teams", function () { send("/balance"); }, "/balance"));
	quick.appendChild(btn("Reset points", function () { send("/reset points", "Reset everyone's points?"); }, "/reset points"));
	quick.appendChild(btn("Reload config file", function () { send("/refresh"); }, "/refresh: apply the saved server.json without a restart"));
	quick.appendChild(btn("Players", function () { send("/players"); }));
	quick.appendChild(btn("Info", function () { send("/info"); }));
	quick.appendChild(btn("Endpoints", function () { send("/endpoints"); }));
	quick.appendChild(btn("Cancel vote", function () { send("/vote cancel"); }));
	controls.appendChild(quick);

	row("Change level", text("episode/level or level"), "Load", function (v) { return "/set level " + v; }, function (v) { return "Load " + v + " now?"; });
	row("Game mode", select(["battle", "teambattle", "race", "teamrace", "treasurehunt", "teamtreasurehunt", "capturetheflag", "cooperation"]), "Set", function (v) { return "/set mode " + v; }, function (v) { return "Switch to " + v + "? Pick a mode the level is made for."; });
	row("Playlist entry", text("index"), "Go", function (v) { return "/playlist " + v; });
	var setVar = select(["kills", "laps", "treasure", "name", "welcome", "spawning", "teamselect", "autobalance", "friendlyfire", "teamcount"]);
	var setVal = text("value");
	var setLabel = el("label", "Setting ");
	setLabel.appendChild(setVar);
	setLabel.appendChild(document.createTextNode(" "));
	setLabel.appendChild(setVal);
	setLabel.appendChild(btn("Set", function () { if (setVal.value.trim() !== "") { send("/set " + setVar.value + " " + setVal.value.trim()); setVal.value = ""; } }));
	controls.appendChild(setLabel);
	row("Message to all", text("text"), "Send", function (v) { return "/alert " + v; });
	var raw = text("any console command, e.g. /ip #1");
	raw.style.width = "520px";
	raw.addEventListener("keydown", function (e) { if (e.key === "Enter" && raw.value.trim() !== "") { send(raw.value.trim()); raw.value = ""; } });
	var rl = el("label", "Console ");
	rl.appendChild(raw);
	controls.appendChild(rl);
	controls.appendChild(out);

	var pause = btn("Pause updates", function () { paused = !paused; pause.textContent = paused ? "Resume updates" : "Pause updates"; });

	root.textContent = "";
	var head = el("h3", "Live ");
	head.appendChild(pause);
	root.appendChild(head);
	root.appendChild(state);
	root.appendChild(players);
	root.appendChild(bans);
	root.appendChild(controls);

	function kv(table, k, v) {
		var tr = el("tr");
		tr.appendChild(el("th", k));
		tr.appendChild(el("td", v));
		table.appendChild(tr);
	}

	function render(s) {
		state.textContent = "";
		players.textContent = "";
		bans.textContent = "";
		if (s.error) {
			state.appendChild(el("p", s.error, "note"));
			return;
		}
		var age = Math.max(0, Math.round(Date.now() / 1000 - s.time));
		var t = el("table");
		kv(t, "Server", s.name + "  (protocol " + s.protocol + ")");
		kv(t, "Level", s.level + (s.levelTitle ? "  \u2013 " + s.levelTitle : ""));
		kv(t, "Mode / state", s.mode + " / " + s.state + (s.timeLeftSecs > 0 ? "  (" + fmtSecs(s.timeLeftSecs) + " left)" : ""));
		kv(t, "Players", s.players.length + " of " + s.maxPlayers + " (round starts with " + s.minPlayers + ")");
		kv(t, "Limits", "kills " + s.totalKills + ", laps " + s.totalLaps + ", treasure " + s.totalTreasure + ", idle kick " + (s.idleKickSecs > 0 ? s.idleKickSecs + " s" : "off"));
		kv(t, "Teams", "friendly fire " + (s.friendlyFire ? "on" : "off") + ", team selection " + (s.teamSelection ? "on" : "off"));
		if (s.playlistLength > 0) {
			kv(t, "Playlist", "entry " + s.playlistIndex + " of " + s.playlistLength + ": " + s.playlist.map(function (e, i) { return (i === s.playlistIndex ? "[" : "") + e.level + " " + e.mode + (i === s.playlistIndex ? "]" : ""); }).join(", "));
		}
		kv(t, "Updated", age + " s ago, frame " + s.frame);
		state.appendChild(t);

		players.appendChild(el("h4", "Players"));
		if (s.players.length === 0) {
			players.appendChild(el("p", "Nobody connected.", "note"));
		} else {
			var pt = el("table");
			var cols = ["#", "Name", "Team", "Pos", "Points", "K/D", "Laps", "Treasure", "Ping", "Jitter", "Loss", "In", "Out", "Idle", "State", "HP", "Lives", "X,Y", "Address", "Player ID", ""];
			var hr = el("tr");
			cols.forEach(function (c) { hr.appendChild(el("th", c)); });
			pt.appendChild(hr);
			s.players.forEach(function (p) {
				var tr = el("tr");
				[p.index >= 0 ? p.index : "-", p.name + (p.admin ? " (admin)" : ""), p.team >= 0 ? p.team : "-", p.position, p.points + " (" + p.pointsInRound + ")",
					p.kills + "/" + p.deaths, p.laps, p.treasure, (p.pingMs !== undefined ? p.pingMs + " ms" : (p.lastHeardMs !== undefined ? "heard " + p.lastHeardMs + " ms ago" : "-")), (p.jitterMs !== undefined ? p.jitterMs + " ms" : "-"),
					(p.lossPermille !== undefined ? (p.lossPermille / 10).toFixed(1) + "%" : "-"), (p.bytesInPerSec !== undefined ? fmtBytes(p.bytesInPerSec) : "-"),
					(p.bytesOutPerSec !== undefined ? fmtBytes(p.bytesOutPerSec) : "-"), p.idleSecs + " s", p.levelState, (p.health !== undefined ? p.health : "-"),
					(p.lives !== undefined ? p.lives : "-"), (p.x !== undefined ? p.x + "," + p.y : "-"), p.address || "", p.uuid || ""].forEach(function (v) { tr.appendChild(el("td", v)); });
				var td = el("td");
				td.appendChild(btn("Kick", function () { send("/kick " + who(p), "Kick " + p.name + "?"); }));
				td.appendChild(btn("Ban", function () {
					var why = window.prompt("Ban " + p.name + " (player ID and address). Reason:", "");
					if (why !== null) send("/ban " + who(p) + (why.trim() ? " " + why.trim() : ""));
				}));
				if (p.index >= 0) td.appendChild(btn("Kill", function () { send("/kill " + who(p), "Kill " + p.name + "'s player?"); }, "respawns the player"));
				td.appendChild(btn("IP", function () { send("/ip " + who(p)); }));
				tr.appendChild(td);
				pt.appendChild(tr);
			});
			players.appendChild(pt);
		}

		if (s.bans && s.bans.length > 0) {
			bans.appendChild(el("h4", "Bans (this session; add them to server.json to keep them)"));
			var bt = el("table");
			s.bans.forEach(function (b) {
				var tr = el("tr");
				tr.appendChild(el("td", b.kind));
				tr.appendChild(el("td", b.key));
				tr.appendChild(el("td", b.note));
				var td = el("td");
				td.appendChild(btn("Unban", function () { send("/unban " + b.key); }));
				tr.appendChild(td);
				bt.appendChild(tr);
			});
			bans.appendChild(bt);
		}
	}

	function poll() {
		if (paused) return;
		fetch("/api/live/" + encodeURIComponent(name), { credentials: "same-origin" })
			.then(function (r) { return r.json(); })
			.then(render)
			.catch(function () { state.textContent = "Lost contact with jjadmin."; });
	}
	poll();
	setInterval(poll, 2000);
})();
