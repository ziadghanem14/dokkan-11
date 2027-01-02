import { storageScope } from './api';
import { EN } from './translations';

export type Lang = 'ar' | 'en';

const key = () => `cashier.lang${storageScope()}`;

let memoryLang: Lang = 'ar';
export function currentLang(): Lang {
  try {
    return localStorage.getItem(key()) === 'en' ? 'en' : 'ar';
  } catch {
    return memoryLang;
  }
}

export function locale(): string {
  return currentLang() === 'en' ? 'en-GB' : 'ar-EG';
}

const fragmentRe = new RegExp(
  Object.keys(EN)
    .filter((k) => k.length >= 3 && !k.includes('${') && !k.includes('{}'))
    .sort((a, b) => b.length - a.length)
    .map((k) => k.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
    .join('|'),
  'g',
);

const patterns: Array<{ re: RegExp; names: string[]; out: string }> = [];
for (const [ar, en] of Object.entries(EN)) {
  if (!ar.includes('${') && !ar.includes('{}') && !/\{[a-z_]+\}/.test(ar)) continue;
  const names: string[] = [];
  const source = ar
    .split(/(\$\{[^}]+\}|\{\}|\{[a-z_]+\})/g)
    .map((part) => {
      const m = /^\$\{([^}]+)\}$/.exec(part) ?? /^\{([a-z_]*)\}$/.exec(part);
      if (m) {
        names.push(m[1]);
        return '(.+?)';
      }
      return part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    })
    .join('');
  patterns.push({ re: new RegExp(`^${source}$`), names, out: en });
}

/** Translate one UI string. Arabic is the source language and the
 *  dictionary key; unknown text (shop/item/customer names, server
 *  text without a mapping) passes through unchanged. */
const cache = new Map<string, string>();
export function translateText(text: string): string {
  const hit = cache.get(text);
  if (hit !== undefined && currentLang() === 'en') return hit;
  const out = translateUncached(text);
  if (currentLang() === 'en') cache.set(text, out);
  return out;
}
function translateUncached(text: string): string {
  if (currentLang() !== 'en' || !/[\u0600-\u06FF]/.test(text)) return text;
  const trimmed = text.trim();
  const exact = EN[trimmed];
  if (exact) return text.replace(trimmed, exact);
  for (const p of patterns) {
    const m = p.re.exec(trimmed);
    if (!m) continue;
    let i = 0;
    const out = p.out.replace(/\$\{([^}]+)\}|\{([a-z_]*)\}/g, (_all, a: string, b: string) => {
      const name = a ?? b;
      const idx = name ? p.names.indexOf(name) : i;
      i += 1;
      return m[(idx >= 0 ? idx : i - 1) + 1] ?? '';
    });
    return text.replace(trimmed, out);
  }
  // Fragments inside a longer line (labels beside numbers, units).
  return text.replace(fragmentRe, (m) => EN[m] ?? m);
}

export function t(ar: string): string {
  return translateText(ar);
}

const originalText = new WeakMap<Text, string>();
const originalAttrs = new WeakMap<Element, Map<string, string>>();
const seenText = new Set<Text>();
const seenAttrs = new Set<Element>();
const ATTRS = ['placeholder', 'title', 'aria-label', 'alt'];
let observer: MutationObserver | null = null;
let applying = false;

function applyNode(root: Node) {
  const en = currentLang() === 'en';
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let node: Node | null;
  while ((node = walker.nextNode())) {
    const text = node as Text;
    if (!originalText.has(text)) {
      if (!/[\u0600-\u06FF]/.test(text.data)) continue;
      originalText.set(text, text.data);
      seenText.add(text);
    }
    const original = originalText.get(text)!;
    const next = en ? translateText(original) : original;
    if (text.data !== next) text.data = next;
  }
  const elements =
    root instanceof Element ? [root, ...root.querySelectorAll('*')] : [...document.querySelectorAll('*')];
  for (const el of elements) {
    for (const attr of ATTRS) {
      const value = el.getAttribute(attr);
      if (value === null) continue;
      let saved = originalAttrs.get(el);
      if (!saved?.has(attr)) {
        if (!/[\u0600-\u06FF]/.test(value)) continue;
        saved ??= new Map();
        saved.set(attr, value);
        originalAttrs.set(el, saved);
        seenAttrs.add(el);
      }
      const original = saved.get(attr)!;
      const next = en ? translateText(original) : original;
      if (value !== next) el.setAttribute(attr, next);
    }
  }
}

export function applyLang() {
  if (typeof document === 'undefined') return;
  const lang = currentLang();
  document.documentElement.lang = lang;
  document.documentElement.dir = lang === 'en' ? 'ltr' : 'rtl';
  document.title = 'Cashier';
  if (!document.body) return;
  applying = true;
  try {
    if (lang === 'en') {
      applyNode(document.body);
    } else {
      for (const text of seenText) {
        const original = originalText.get(text);
        if (original !== undefined && text.data !== original) text.data = original;
      }
      for (const el of seenAttrs) {
        for (const [attr, original] of originalAttrs.get(el) ?? []) {
          if (el.getAttribute(attr) !== original) el.setAttribute(attr, original);
        }
      }
    }
  } finally {
    applying = false;
  }
  if (!observer) {
    observer = new MutationObserver((mutations) => {
      if (applying || currentLang() !== 'en') return;
      applying = true;
      try {
        for (const m of mutations) {
          if (m.type === 'characterData') {
            const text = m.target as Text;
            if (/[\u0600-\u06FF]/.test(text.data)) {
              originalText.set(text, text.data);
              seenText.add(text);
              const next = translateText(text.data);
              if (next !== text.data) text.data = next;
            }
          } else {
            m.addedNodes.forEach((n) => applyNode(n));
            if (m.type === 'attributes' && m.target instanceof Element) applyNode(m.target);
          }
        }
      } finally {
        applying = false;
      }
    });
    observer.observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ATTRS,
    });
  }
}

export function setLang(lang: Lang) {
  memoryLang = lang;
  try {
    localStorage.setItem(key(), lang);
  } catch {
    // best-effort
  }
  applyLang();
  if (typeof window !== 'undefined') window.dispatchEvent(new CustomEvent('cashier:lang', { detail: lang }));
}
