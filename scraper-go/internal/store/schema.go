package store

import _ "embed"

// schemaDDL is schema.sql, applied verbatim on Open. It is idempotent (CREATE
// TABLE IF NOT EXISTS / CREATE INDEX IF NOT EXISTS), so re-opening an existing DB
// is a no-op. The WAL and foreign_keys pragmas are set separately in Open as
// connection pragmas rather than embedded here.
//
//go:embed schema.sql
var schemaDDL string
