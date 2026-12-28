// Selection only. No document modifications. Bound work on very large pages.
(() => {
  const query = __QUERY__.toLowerCase();
  const selection = window.getSelection();
  if (!document.body || !selection) return "Unavailable";
  selection.removeAllRanges();
  if (!query) return "";
  const walker = document.createTreeWalker(document.body, 4);
  const hits = [];
  let visited = 0, bytes = 0, capped = false;
  for (let node; (node = walker.nextNode());) {
    if (++visited > 20000 || (bytes += node.length) > 2000000 || hits.length >= 1000) {
      capped = true;
      break;
    }
    const el = node.parentElement;
    if (!el || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE)$/.test(el.tagName)) continue;
    const text = node.data.toLowerCase();
    let offset = text.indexOf(query);
    if (offset < 0 || !el.getClientRects().length) continue;
    while (offset >= 0 && hits.length < 1000) {
      hits.push([node, offset]);
      offset = text.indexOf(query, offset + query.length);
    }
  }
  if (!hits.length) return capped ? "Limit reached" : "No results";
  const i = __INDEX__ % hits.length;
  const [node, start] = hits[i];
  const range = document.createRange();
  range.setStart(node, start);
  range.setEnd(node, start + query.length);
  selection.addRange(range);
  node.parentElement.scrollIntoView({block:"center", inline:"nearest"});
  return (i + 1) + " of " + hits.length + (capped ? "+" : "");
})()