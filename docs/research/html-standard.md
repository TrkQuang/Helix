# WHATWG HTML Living Standard Notes (Parsing)

- **Access Date**: 2026-12-23
- **Sources**:
  - `https://html.spec.whatwg.org/` (Section 13.2: Parsing HTML documents)
- **Inspection Scope**: Official specification structure and parsing-model summaries.

## Pipeline Overview

HTML parsing converts a stream of bytes/Unicode code points into a `Document` DOM tree through two tightly coupled, reentrant state machines:

1. **Input Byte Stream & Encoding Sniffing** (UTF-8 default, BOM/meta sniffing in later phases).
2. **Tokenization (§13.2.5)**: Character-by-character state machine emitting `DOCTYPE`, `StartTag`, `EndTag`, `Comment`, `Character`, and `EOF` tokens.
3. **Tree Construction (§13.2.6)**: Consumes tokens according to the current **insertion mode** and mutates the DOM tree.

## Parse State (§13.2.4)

- **Insertion mode** (and original insertion mode for switching back from `text` mode).
- **Stack of open elements** tracking currently unclosed elements.
- **List of active formatting elements** (supporting misnested `<b><i></b></i>` recovery).
- **Element pointers**: `head` element pointer, `form` element pointer.
- **Flags**: `frameset-ok`, `foster parenting`, scripting flag, quirks mode (`no-quirks`, `quirks`, `limited-quirks`).

## Key Tokenizer States (§13.2.5)

Over 80 distinct states including:
- `Data` (default text state)
- `RCDATA` (`<title>`, `<textarea>`), `RAWTEXT` (`<style>`, `<xmp>`), `Script data` (`<script>`), `PLAINTEXT`
- `Tag open`, `End tag open`, `Tag name`, self-closing start tag
- Attribute name/value states (double-quoted, single-quoted, unquoted)
- Character reference states (named entities like `&amp;`, numeric decimal/hex entities like `&#x1F600;`)
- Comment and `DOCTYPE` states

## Tree Construction Highlights (§13.2.6)

- **Insertion modes**: `initial`, `before html`, `before head`, `in head`, `after head`, `in body`, `text`, table modes (`in table`, `in caption`, `in column group`, `in table body`, `in row`, `in cell`), `in select`, `in template`, `after body`, `in frameset`, `after after body`.
- **Error recovery**: Parse errors are recorded diagnostically (into `DiagnosticSink`) but **never abort parsing**. Every malformed input has a deterministic recovered DOM tree.
- **Implied end tags**: Automatic closure of elements such as `<p>`, `<li>`, `<dt>`, `<dd>`, `<td>`, `<th>`, `<tr>`.
- **Adoption agency algorithm**: Deterministic recovery for misnested formatting elements (`<b>`, `<i>`, `<a>`, etc.).
- **Foster parenting**: Relocation of stray content placed directly inside table structures.
- **Foreign content**: Namespace switching for `<svg>` and `<math>` subtrees.
- **Reentrancy**: `<script>` elements can invoke `document.write()` mid-parse (handled in Phase 9).
- **Fragment parsing algorithm**: Required for `innerHTML` and isolated subtree parsing.

## Helix Design Implications (`helix-html`, Phase 2)

- Use `helix-core::intern::StringInterner::intern_ascii_lowercase` for HTML tag and attribute names.
- Emit non-fatal parse errors into `helix-core::diagnostics::DiagnosticSink` (bounded memory).
- Enforce `ResourceLimits::max_dom_depth` and `max_dom_nodes` during tree construction to defend against hostile deeply nested documents.
- Validate incrementally against `html5lib-tests` tokenizer and tree-construction fixtures.
