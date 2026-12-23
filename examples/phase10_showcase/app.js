(function () {
  var mutationCount = 0;
  var badge = document.getElementById("mutation-badge");
  var observer = new MutationObserver(function (records) {
    mutationCount += records.length;
    if (badge) {
      badge.textContent = "Mutations: " + mutationCount;
    }
  });
  observer.observe(document.getElementById("workspace"), {
    childList: true,
    attributes: true,
    characterData: true,
    subtree: true,
  });

  // 1. Counter
  var count = 0;
  var countEl = document.getElementById("counter-value");
  var countStatus = document.getElementById("counter-status");
  function updateCount(next, reason) {
    count = next;
    countEl.textContent = String(count);
    countStatus.textContent = "Last action: " + reason + " (value=" + count + ")";
  }
  document.getElementById("btn-inc").addEventListener("click", function () {
    updateCount(count + 1, "+1");
  });
  document.getElementById("btn-dec").addEventListener("click", function () {
    updateCount(count - 1, "-1");
  });
  document.getElementById("btn-reset").addEventListener("click", function () {
    updateCount(0, "reset");
  });

  // 2. CSSOM & getComputedStyle
  var swatch = document.getElementById("swatch");
  var readout = document.getElementById("computed-readout");
  function syncComputed() {
    var bg = window.getComputedStyle(swatch).getPropertyValue("background-color");
    readout.textContent = "bg: " + bg;
  }
  syncComputed();
  document.getElementById("btn-theme").addEventListener("click", function () {
    var active = swatch.classList.toggle("swatch-active");
    swatch.style.setProperty("border-width", active ? "2px" : "1px");
    swatch.textContent = active ? "Highlighted Surface" : "Active Surface";
    syncComputed();
  });

  // 3. Dynamic Cards & Event Delegation
  var nextCardId = 2;
  var cardList = document.getElementById("card-list");
  document.getElementById("btn-add-card").addEventListener("click", function () {
    var id = nextCardId++;
    var row = document.createElement("div");
    row.className = "card-item";
    row.setAttribute("data-id", String(id));
    var label = document.createElement("span");
    label.className = "card-label";
    label.textContent = "Node #" + id + " (created by JS)";
    var rm = document.createElement("button");
    rm.className = "btn-remove";
    rm.textContent = "Remove";
    row.appendChild(label);
    row.appendChild(rm);
    cardList.appendChild(row);
  });
  cardList.addEventListener("click", function (ev) {
    var btn = ev.target && ev.target.closest ? ev.target.closest(".btn-remove") : null;
    if (btn) {
      var item = btn.closest(".card-item");
      if (item) {
        item.remove();
      }
    }
  });

  // 4. Async Ordering (Promise + queueMicrotask + setTimeout)
  var order = [];
  Promise.resolve().then(function () {
    order.push("promise");
  });
  queueMicrotask(function () {
    order.push("microtask");
  });
  setTimeout(function () {
    order.push("timeout");
    document.getElementById("async-order").textContent = "ORDER: " + order.join(" > ");
  }, 5);

  // 5. Fetch GET, POST, and AbortController
  fetch("/api/status")
    .then(function (r) { return r.json(); })
    .then(function (d) {
      document.getElementById("fetch-get-out").textContent =
        "GET: " + d.engine + " (" + d.phase + ")";
    })
    .catch(function (e) {
      document.getElementById("fetch-get-out").textContent = "GET err: " + e.message;
    });

  fetch("/api/echo", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ ping: "helix-js" }),
  })
    .then(function (r) { return r.json(); })
    .then(function (d) {
      document.getElementById("fetch-post-out").textContent = "POST echo: " + d.ping;
    })
    .catch(function (e) {
      document.getElementById("fetch-post-out").textContent = "POST err: " + e.message;
    });

  var ac = new AbortController();
  ac.abort();
  fetch("/api/status", { signal: ac.signal })
    .then(function () {
      document.getElementById("fetch-abort-out").textContent = "ABORT: unexpected ok";
    })
    .catch(function (e) {
      document.getElementById("fetch-abort-out").textContent = "ABORT: " + e.name;
    });
})();
