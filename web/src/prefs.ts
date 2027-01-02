// Per-device preferences (this PC/phone only, never synced): dark
// mode, touch sizing, sale confirmation sound, idle auto-lock.
export interface DevicePrefs {
  dark: boolean;
  touch: boolean;
  sound: boolean;
  autoLockMinutes: number;
}

const KEY = 'cashier.device_prefs';
const DEFAULTS: DevicePrefs = { dark: false, touch: false, sound: false, autoLockMinutes: 0 };

export function loadPrefs(): DevicePrefs {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return { ...DEFAULTS };
    const parsed = JSON.parse(raw) as Partial<DevicePrefs>;
    return {
      dark: Boolean(parsed.dark),
      touch: Boolean(parsed.touch),
      sound: Boolean(parsed.sound),
      autoLockMinutes: Number(parsed.autoLockMinutes) || 0,
    };
  } catch {
    return { ...DEFAULTS };
  }
}

export function savePrefs(patch: Partial<DevicePrefs>): DevicePrefs {
  const next = { ...loadPrefs(), ...patch };
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    // best-effort: preferences must never break selling
  }
  window.dispatchEvent(new CustomEvent('cashier:prefs', { detail: next }));
  return next;
}

export function applyPrefs(prefs: DevicePrefs = loadPrefs()) {
  const root = document.documentElement;
  root.classList.toggle('dark', prefs.dark);
  root.classList.toggle('touch', prefs.touch);
  root.style.colorScheme = prefs.dark ? 'dark' : 'light';
}

let audioContext: AudioContext | null = null;

/** Two short confirmation beeps after a completed sale, when enabled. */
export function playSuccessSound() {
  try {
    if (!loadPrefs().sound) return;
    const Ctor =
      window.AudioContext ??
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctor) return;
    audioContext ??= new Ctor();
    const ctx = audioContext;
    if (ctx.state === 'suspended') void ctx.resume();
    const start = ctx.currentTime;
    [880, 1320].forEach((frequency, index) => {
      const oscillator = ctx.createOscillator();
      const gain = ctx.createGain();
      const at = start + index * 0.09;
      oscillator.type = 'sine';
      oscillator.frequency.value = frequency;
      gain.gain.setValueAtTime(0.0001, at);
      gain.gain.exponentialRampToValueAtTime(0.12, at + 0.015);
      gain.gain.exponentialRampToValueAtTime(0.0001, at + 0.09);
      oscillator.connect(gain).connect(ctx.destination);
      oscillator.start(at);
      oscillator.stop(at + 0.1);
    });
  } catch {
    // sound is decoration; never surface an error for it
  }
}
