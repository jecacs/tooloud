import { transportFor } from "../../src/playback/transport.ts";

declare global {
  interface Window {
    offlineTransportFor: typeof transportFor;
  }
}

// Vite serves this as a browser module for the OfflineAudioContext checks.
window.offlineTransportFor = transportFor;
