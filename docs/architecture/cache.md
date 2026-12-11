# Cache

### File cache expiry by modification time
**Chose:** one time-to-live per File cache, checked against each file's modification time; the size cap is enforced by the periodic sweep, oldest files first.
**Over:** an expiry header in each file, or an index; eviction on every write.
**Because:** a read needs only `stat`, the sweep never opens a file, and a crash leaves nothing to repair. A cache may overshoot its cap until the next sweep.
**Revisit if:** a source needs per-response lifetimes (`Cache-Control`), or a cache grows fast enough that the overshoot matters.
