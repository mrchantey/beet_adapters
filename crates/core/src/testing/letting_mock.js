// What an invented letting site's pages do by themselves. `names` holds the
// selectors its adapter knows them by, `held` what this page is.
(async (names, held) => {
	const one = (selector) => document.querySelector(selector);
	const list = one("[data-mock-list]");
	const ask = async (params, options) => {
		const url = new URL(location.href);
		for (const [name, value] of Object.entries(params)) url.searchParams.set(name, value);
		const answer = await fetch(url, options);
		return { status: answer.status, body: JSON.parse(await answer.text()) };
	};

	// another's page in the place of this one, which is not loaded for it
	const drift = (moment) => {
		if (held.drift?.moment !== moment) return;
		history.replaceState(null, "", held.drift.url);
		(list ?? one("[data-mock-booking]")).innerHTML = held.drift.rows;
	};
	setTimeout(() => drift("Loading"), 500);

	// further rows, as the end of what is there is scrolled to
	let asking = false;
	let done = !held.further;
	list?.addEventListener("scroll", async () => {
		const isAtEnd = held.fromEnd
			? list.scrollTop < 8
			: list.scrollTop + list.clientHeight > list.scrollHeight - 8;
		if (!isAtEnd || asking || done) return;
		asking = true;
		try {
			const { body } = await ask({ "mock-count": list.children.length });
			done = !body.further;
			list.insertAdjacentHTML(held.fromEnd ? "afterbegin" : "beforeend", body.rows);
		} catch {
			// a site says nothing of a page that did not come
		} finally {
			asking = false;
		}
	});
	if (held.fromEnd && list) list.scrollTop = list.scrollHeight;
	if (held.pager) setTimeout(() => one("[data-mock-pager]").innerHTML = held.pager, 300);

	// a message, sent by its button and by enter alone
	const composer = names.composer && one(names.composer);
	if (composer) {
		const read = () => composer.value ?? composer.innerText;
		const write = (text) => "value" in composer ? (composer.value = text) : (composer.innerText = text);
		const send = async () => {
			const text = read();
			if (!text.trim()) return;
			write("");
			one("[data-mock-refusal]").innerHTML = "";
			const hold = document.createElement("div");
			hold.innerHTML = held.unsent;
			const row = hold.firstElementChild;
			for (const node of [row, ...row.querySelectorAll("*")])
				if (node.childNodes.length === 1 && node.textContent === "MOCK_TEXT") node.innerText = text;
			if (!held.isEager) list.append(row);
			try {
				const { status, body } = await ask({ "mock-send": "" }, { method: "POST", body: text });
				if (held.isEager) return void setTimeout(() => list.append(row), 4000);
				if (status === 200 && held.reloads) return location.reload();
				if (status === 200) {
					one("[data-mock-refusal]").innerHTML = body.refusal;
					if (body.refusal) await new Promise((done) => setTimeout(done, 2500));
					row.outerHTML = body.row;
					return;
				}
				row.remove();
				write(text);
				one("[data-mock-refusal]").innerHTML = body.refusal;
			} catch {
				// it stays there, unsent
			}
		};
		one(names.send).addEventListener("click", send);
		composer.addEventListener("input", () => drift("Typing"));
		composer.addEventListener("keydown", (event) => {
			if (event.key !== "Enter" || (event.shiftKey && !held.isEager)) return;
			event.preventDefault();
			send();
		});
	}

	// an answer, each of its buttons making way for the next
	for (const [answer, steps] of Object.entries(held.answers ?? {})) {
		const show = (index) => {
			const hold = one("[data-mock-buttons]");
			hold.insertAdjacentHTML("beforeend", steps[index]);
			hold.lastElementChild.addEventListener("click", async () => {
				hold.innerHTML = "";
				drift("Answering");
				if (index + 1 < steps.length) return show(index + 1);
				try {
					const { body } = await ask({ "mock-answer": answer }, { method: "POST" });
					if (held.inPlace) one("[data-mock-booking]").innerHTML = body.booking;
				} catch {
					// it says nothing more
				}
			});
		};
		show(0);
	}

	// whatever arrives, shown as it does
	if (held.isLive) {
		let last;
		setInterval(async () => {
			const url = new URL(location.href);
			const rows = await (await fetch(url.pathname + url.search, { headers: { "x-mock-live": "1" } })).text();
			if (last !== undefined && rows !== last) list.innerHTML = rows;
			last = rows;
		}, 200);
	}
})
