const EMPTY = Symbol("lru-empty");

/**
 * Small bounded O(1) LRU map and set backed by JavaScript's insertion-ordered Map/Set.
 * Used for session caches (image measurements, tints, decoded art URLs, SVG corner masks)
 * so memory stays flat across long browsing sessions.
 */
export class LruMap<K, V> {
  private readonly map = new Map<K, V>();
  private lastKey: K | typeof EMPTY = EMPTY;
  private lastVal: V | undefined = undefined;
  private mayHaveUndefined = false;

  constructor(readonly max: number) {}

  get size(): number {
    return this.map.size;
  }

  has(key: K): boolean {
    return key === this.lastKey || this.map.has(key);
  }

  get(key: K): V | undefined {
    if (key === this.lastKey) return this.lastVal;
    const value = this.map.get(key);
    if (value === undefined && (!this.mayHaveUndefined || !this.map.has(key))) return undefined;
    this.map.delete(key);
    this.map.set(key, value as V);
    this.lastKey = key;
    this.lastVal = value;
    return value;
  }

  set(key: K, value: V): this {
    if (value === undefined) this.mayHaveUndefined = true;
    if (key === this.lastKey) {
      this.map.set(key, value);
      this.lastVal = value;
      return this;
    }
    if (!this.map.delete(key) && this.map.size >= this.max) {
      const oldest = this.map.keys().next().value;
      if (oldest !== undefined) {
        if (oldest === this.lastKey) {
          this.lastKey = EMPTY;
          this.lastVal = undefined;
        }
        this.map.delete(oldest);
      }
    }
    this.map.set(key, value);
    this.lastKey = key;
    this.lastVal = value;
    return this;
  }

  delete(key: K): boolean {
    if (key === this.lastKey) {
      this.lastKey = EMPTY;
      this.lastVal = undefined;
    }
    return this.map.delete(key);
  }

  clear(): void {
    this.lastKey = EMPTY;
    this.lastVal = undefined;
    this.mayHaveUndefined = false;
    this.map.clear();
  }
}

export class LruSet<K> {
  private readonly set = new Set<K>();
  private lastKey: K | typeof EMPTY = EMPTY;

  constructor(readonly max: number) {}

  get size(): number {
    return this.set.size;
  }

  has(key: K): boolean {
    return key === this.lastKey || this.set.has(key);
  }

  add(key: K): this {
    if (key === this.lastKey) return this;
    if (!this.set.delete(key) && this.set.size >= this.max) {
      const oldest = this.set.values().next().value;
      if (oldest !== undefined) {
        if (oldest === this.lastKey) this.lastKey = EMPTY;
        this.set.delete(oldest);
      }
    }
    this.set.add(key);
    this.lastKey = key;
    return this;
  }

  delete(key: K): boolean {
    if (key === this.lastKey) this.lastKey = EMPTY;
    return this.set.delete(key);
  }

  clear(): void {
    this.lastKey = EMPTY;
    this.set.clear();
  }
}
