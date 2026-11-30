/**
 * Small bounded O(1) LRU map and set backed by JavaScript's insertion-ordered Map/Set.
 * Used for session caches (image measurements, tints, decoded art URLs, SVG corner masks)
 * so memory stays flat across long browsing sessions.
 */
export class LruMap<K, V> {
  private readonly map = new Map<K, V>();

  constructor(readonly max: number) {}

  get size(): number {
    return this.map.size;
  }

  has(key: K): boolean {
    return this.map.has(key);
  }

  get(key: K): V | undefined {
    if (!this.map.has(key)) return undefined;
    const value = this.map.get(key)!;
    this.map.delete(key);
    this.map.set(key, value);
    return value;
  }

  set(key: K, value: V): this {
    if (this.map.has(key)) this.map.delete(key);
    else if (this.map.size >= this.max) {
      const oldest = this.map.keys().next().value;
      if (oldest !== undefined) this.map.delete(oldest);
    }
    this.map.set(key, value);
    return this;
  }

  delete(key: K): boolean {
    return this.map.delete(key);
  }

  clear(): void {
    this.map.clear();
  }
}

export class LruSet<K> {
  private readonly set = new Set<K>();

  constructor(readonly max: number) {}

  get size(): number {
    return this.set.size;
  }

  has(key: K): boolean {
    return this.set.has(key);
  }

  add(key: K): this {
    if (this.set.has(key)) this.set.delete(key);
    else if (this.set.size >= this.max) {
      const oldest = this.set.values().next().value;
      if (oldest !== undefined) this.set.delete(oldest);
    }
    this.set.add(key);
    return this;
  }

  delete(key: K): boolean {
    return this.set.delete(key);
  }

  clear(): void {
    this.set.clear();
  }
}
