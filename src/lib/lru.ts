export class LruMap<K, V> {
  private readonly map = new Map<K, V>();
  constructor(readonly max: number) {}
  get size(): number { return this.map.size; }
  has(key: K): boolean { return this.map.has(key); }
  delete(key: K): boolean { return this.map.delete(key); }
  clear(): void { this.map.clear(); }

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
}

export class LruSet<K> {
  private readonly map: LruMap<K, true>;
  constructor(readonly max: number) { this.map = new LruMap(max); }
  get size(): number { return this.map.size; }
  has(key: K): boolean { return this.map.has(key); }
  add(key: K): this { this.map.set(key, true); return this; }
  delete(key: K): boolean { return this.map.delete(key); }
  clear(): void { this.map.clear(); }
}
