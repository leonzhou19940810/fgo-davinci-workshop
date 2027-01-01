import { useEffect } from "react";
import { listen } from "../../tauri";

/** Two short tones, drawn here so no sound file has to ship. */
export function playRunNotice() {
  const context = new AudioContext();
  const end = context.currentTime + 0.75;
  for (const [at, pitch] of [[0, 880], [0.22, 1174.7]]) {
    const start = context.currentTime + at;
    const tone = context.createOscillator();
    const volume = context.createGain();
    tone.frequency.value = pitch;
    volume.gain.setValueAtTime(0.0001, start);
    volume.gain.exponentialRampToValueAtTime(0.25, start + 0.02);
    volume.gain.exponentialRampToValueAtTime(0.0001, end);
    tone.connect(volume).connect(context.destination);
    tone.start(start);
    tone.stop(end);
  }
  void context.resume();
  setTimeout(() => void context.close(), 1500);
}

export function useRunNoticeSound() {
  useEffect(() => {
    const subscription = listen("run-notice", playRunNotice);
    return () => { void subscription.then(stop => stop()).catch(() => {}); };
  }, []);
}
