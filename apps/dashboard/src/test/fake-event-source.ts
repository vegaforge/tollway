/**
 * A fake EventSource for hook tests: tests dispatch named SSE events on it
 * synchronously instead of running a server.
 */

type FakeListener = (event: MessageEvent | Event) => void;

export class FakeEventSource {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;

  readyState = FakeEventSource.OPEN;
  url: string;
  private listeners: Map<string, FakeListener[]> = new Map();

  constructor(url: string) {
    this.url = url;
    FakeEventSource.instances.push(this);
    // Dispatch open asynchronously like a real EventSource.
    queueMicrotask(() => this.dispatch("open", new Event("open")));
  }

  static instances: FakeEventSource[] = [];
  static reset() {
    FakeEventSource.instances = [];
  }
  static latest(): FakeEventSource {
    const last = FakeEventSource.instances[FakeEventSource.instances.length - 1];
    if (!last) throw new Error("No FakeEventSource instances");
    return last;
  }

  addEventListener(type: string, listener: FakeListener) {
    const list = this.listeners.get(type) ?? [];
    list.push(listener);
    this.listeners.set(type, list);
  }

  removeEventListener(type: string, listener: FakeListener) {
    const list = this.listeners.get(type) ?? [];
    this.listeners.set(
      type,
      list.filter((l) => l !== listener),
    );
  }

  close() {
    this.readyState = FakeEventSource.CLOSED;
  }

  /** Dispatch a named SSE event with a data payload (JSON-stringified). */
  emit(eventType: string, data: unknown, lastEventId = "") {
    // lastEventId is read-only on MessageEvent, so it goes in the init dict.
    const event = new MessageEvent(eventType, { data: JSON.stringify(data), lastEventId });
    this.dispatch(eventType, event);
  }

  dispatch(type: string, event: Event) {
    for (const listener of this.listeners.get(type) ?? []) {
      listener(event);
    }
  }

  emitError() {
    this.readyState = FakeEventSource.CLOSED;
    this.dispatch("error", new Event("error"));
  }
}
