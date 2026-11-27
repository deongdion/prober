// Where a member referred to through a class is declared: in that class, else in one of its
// supertypes, looked at in the order Java resolves the reference.

/**
 * The classes of the input to look in for the declaration of a member of class `raw`, in
 * the order Java resolves one, each once and at most `limit`: a method's in the class and
 * its superclasses, then their interfaces and theirs (JVMS 5.4.3.3); a field's in the
 * class, then its interfaces (and theirs), then its superclass and so on (5.4.3.2).
 * `supersOf(c)` gives the raw names of class `c`'s direct supertypes, superclass first
 * (an interface's first is `java.lang.Object`), or undefined for a class not of the input.
 */
export function lookupOrder(raw, method, supersOf, limit = 64) {
  const out = [];
  const seen = new Set();
  const take = (c) => {
    if (out.length >= limit || seen.has(c) || supersOf(c) === undefined) return false;
    seen.add(c);
    out.push(c);
    return true;
  };
  const interfaces = (c) => (supersOf(c) ?? []).slice(1);
  if (method) {
    const chain = [];
    for (let c = raw; c !== undefined && take(c); c = supersOf(c)?.[0]) chain.push(c);
    const todo = chain.flatMap(interfaces);
    while (todo.length && out.length < limit) {
      const i = todo.shift();
      if (take(i)) todo.push(...interfaces(i));
    }
    return out;
  }
  const visit = (c) => {
    if (!take(c)) return;
    for (const i of interfaces(c)) visit(i);
    const s = supersOf(c)?.[0];
    if (s !== undefined) visit(s);
  };
  visit(raw);
  return out;
}

/**
 * The class declaring what `key` (`f:`/`m:` + raw class name + the rest, see
 * api.classCode) names, of class `raw`, and its key as of that class, as found in the
 * files' marks (`marksOf(c)`, a promise): a field's, the first class of `lookupOrder`
 * declaring it; a method's, the first of the class and its superclasses declaring it, else
 * of the interfaces declaring it the most specific (one no other of them extends; the first
 * of those). Null when none has; undefined when `stale()` became true while waiting (the
 * answer no longer wanted).
 */
export async function declaringClass(raw, key, supersOf, marksOf, stale = () => false) {
  const kind = key.slice(0, 2);
  const method = kind === "m:";
  const rest = key.slice(2 + raw.length);
  const chain = new Set();
  for (let c = raw; c !== undefined && !chain.has(c); c = supersOf(c)?.[0]) chain.add(c);
  const found = [];
  // The supertypes of those found (less specific: not looked in).
  const above = new Set();
  for (const c of lookupOrder(raw, method, supersOf)) {
    if (above.has(c)) continue;
    const own = `${kind}${c}${rest}`;
    const marks = await marksOf(c);
    if (stale()) return undefined;
    if (!marks.some((m) => m.declared && m.key === own)) continue;
    if (!method || chain.has(c)) return { raw: c, key: own };
    found.push(c);
    for (const u of lookupOrder(c, true, supersOf)) if (u !== c) above.add(u);
  }
  const extended = (c) => found.some((o) => o !== c && lookupOrder(o, true, supersOf).includes(c));
  const best = found.find((c) => !extended(c));
  return best === undefined ? null : { raw: best, key: `${kind}${best}${rest}` };
}
