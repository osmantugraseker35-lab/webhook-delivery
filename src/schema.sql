CREATE TABLE IF NOT EXISTS endpoints (
    id TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    description TEXT NOT NULL,
    -- JSON dizisi. Boşsa bütün olaylar gelir.
    events TEXT NOT NULL,
    secret BLOB NOT NULL,
    old_secret BLOB,
    old_secret_until INTEGER,
    enabled INTEGER NOT NULL DEFAULT 1,
    disabled_reason TEXT,
    failing_since INTEGER,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    type TEXT NOT NULL,
    -- Gönderilecek gövdenin son hâli. Her denemede aynı baytlar gider.
    body TEXT NOT NULL,
    key TEXT UNIQUE,
    digest BLOB NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS events_created ON events (created_at);

CREATE TABLE IF NOT EXISTS deliveries (
    -- Silinen kimlik yeniden verilmez, yoldaki isteğin sonucu başka teslime yazılmasın.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event INTEGER NOT NULL REFERENCES events (seq) ON DELETE CASCADE,
    endpoint TEXT NOT NULL REFERENCES endpoints (id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'delivered', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    next_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    finished_at INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS deliveries_due ON deliveries (endpoint, next_at) WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS deliveries_event ON deliveries (event);
CREATE INDEX IF NOT EXISTS deliveries_endpoint ON deliveries (endpoint, id);
CREATE INDEX IF NOT EXISTS deliveries_status ON deliveries (status, id);

CREATE TABLE IF NOT EXISTS attempts (
    id INTEGER PRIMARY KEY,
    delivery INTEGER NOT NULL REFERENCES deliveries (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    duration INTEGER NOT NULL,
    status INTEGER,
    error TEXT,
    response TEXT
) STRICT;
CREATE INDEX IF NOT EXISTS attempts_delivery ON attempts (delivery);

-- Aynı dosyayı kullanan sunucular ve her uç noktanın o anki sahibi.
CREATE TABLE IF NOT EXISTS servers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    seen_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS leases (
    endpoint TEXT PRIMARY KEY REFERENCES endpoints (id) ON DELETE CASCADE,
    server TEXT NOT NULL REFERENCES servers (id) ON DELETE CASCADE
) STRICT;
CREATE INDEX IF NOT EXISTS leases_server ON leases (server);

CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    role TEXT NOT NULL CHECK (role IN ('admin', 'editor', 'publisher', 'viewer')),
    -- JSON dizisi. Boşsa her türü yayınlayabilir.
    events TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    -- Anahtarın SHA-256 özeti. Anahtar rastgele üretildiği için yavaş özet gerekmez.
    digest BLOB NOT NULL UNIQUE,
    ending TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER
) STRICT;

CREATE TABLE IF NOT EXISTS log (
    id INTEGER PRIMARY KEY,
    -- 0.3 ve öncesi "at" bekler, şifreli veritabanını açmaya kalkınca ilk adımda durur.
    happened_at INTEGER NOT NULL,
    user TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    user_id TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE INDEX IF NOT EXISTS log_time ON log (happened_at);

-- Anahtarın doğru olduğunu anlamak için onunla şifrelenmiş tek satır.
CREATE TABLE IF NOT EXISTS vault (
    "check" TEXT NOT NULL
) STRICT;
