"use strict";

// A restart rotates the server token. Retry only an explicit pre-dispatch
// rejection. An interrupted response may already have incurred a charge.
async function studioRequest(payload) {
  const token = document.querySelector("meta[name=flow]");
  for (let attempt = 0; attempt < 2; attempt++) {
    const response = await fetch("/api", {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Flow": token.content },
      body: JSON.stringify(payload),
    });
    let result;
    try {
      result = await response.json();
    } catch {
      throw Error(
        `Unexpected studio response (HTTP ${response.status}). Reopen the saved work to check the result before retrying.`,
      );
    }
    if (response.ok) return result;
    if (response.status === 403 && result?.code === "stale_session" && attempt === 0) {
      const page = await fetch(location.pathname, { cache: "no-store" });
      const fresh = new DOMParser()
        .parseFromString(await page.text(), "text/html")
        .querySelector("meta[name=flow]");
      if (!page.ok || !fresh?.content) throw Error("Refresh the page to reconnect to the studio.");
      token.content = fresh.content;
      continue;
    }
    throw Error(result?.error || "Studio request failed");
  }
}
