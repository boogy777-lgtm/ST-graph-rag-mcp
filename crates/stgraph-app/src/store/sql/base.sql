CREATE TABLE IF NOT EXISTS st_pous (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  pou_type TEXT NOT NULL,
  file_path TEXT NOT NULL,
  start_line INTEGER NOT NULL,
  end_line INTEGER,
  namespace TEXT,
  extends TEXT,
  implements TEXT,
  signature TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS st_variables (
  id TEXT PRIMARY KEY,
  pou_id TEXT NOT NULL,
  name TEXT NOT NULL,
  direction TEXT NOT NULL,
  var_type TEXT NOT NULL,
  default_value TEXT,
  start_line INTEGER,
  end_line INTEGER,
  FOREIGN KEY (pou_id) REFERENCES st_pous(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS st_variable_lists (
  id TEXT PRIMARY KEY,
  file_path TEXT NOT NULL,
  name TEXT NOT NULL,
  direction TEXT NOT NULL,
  start_line INTEGER,
  end_line INTEGER
);

CREATE TABLE IF NOT EXISTS st_types (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  type_kind TEXT NOT NULL,
  file_path TEXT NOT NULL,
  start_line INTEGER NOT NULL,
  end_line INTEGER,
  definition TEXT,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS st_fields (
  id TEXT PRIMARY KEY,
  parent_type_id TEXT NOT NULL,
  name TEXT NOT NULL,
  field_type TEXT NOT NULL,
  default_value TEXT,
  start_line INTEGER,
  end_line INTEGER,
  file_path TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS st_relationships (
  id TEXT PRIMARY KEY,
  from_id TEXT NOT NULL,
  to_id TEXT NOT NULL,
  type TEXT NOT NULL,
  file_path TEXT NOT NULL,
  line INTEGER,
  metadata TEXT
);

CREATE TRIGGER IF NOT EXISTS trg_delete_type_relationships
BEFORE DELETE ON st_types
FOR EACH ROW
BEGIN
  DELETE FROM st_relationships WHERE to_id = OLD.id;
  DELETE FROM st_relationships WHERE from_id = OLD.id;
END;

CREATE TABLE IF NOT EXISTS st_files (
  path TEXT PRIMARY KEY,
  hash TEXT NOT NULL,
  last_indexed INTEGER NOT NULL,
  pou_count INTEGER NOT NULL DEFAULT 0,
  var_count INTEGER NOT NULL DEFAULT 0,
  index_version INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS st_diagnostics (
  id TEXT PRIMARY KEY,
  file_path TEXT NOT NULL,
  line INTEGER NOT NULL,
  column INTEGER,
  severity INTEGER,
  code TEXT,
  message TEXT NOT NULL,
  source TEXT,
  created_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now') * 1000)
);

CREATE INDEX IF NOT EXISTS idx_st_diagnostics_file ON st_diagnostics(file_path);
CREATE INDEX IF NOT EXISTS idx_st_diagnostics_severity ON st_diagnostics(severity);

CREATE INDEX IF NOT EXISTS idx_st_pous_name ON st_pous(name);
CREATE INDEX IF NOT EXISTS idx_st_pous_type ON st_pous(pou_type);
CREATE INDEX IF NOT EXISTS idx_st_pous_file ON st_pous(file_path);
CREATE INDEX IF NOT EXISTS idx_st_variables_pou ON st_variables(pou_id);
CREATE INDEX IF NOT EXISTS idx_st_variables_type ON st_variables(var_type);
CREATE INDEX IF NOT EXISTS idx_st_types_name ON st_types(name);
CREATE INDEX IF NOT EXISTS idx_st_rel_from ON st_relationships(from_id);
CREATE INDEX IF NOT EXISTS idx_st_rel_to ON st_relationships(to_id);
CREATE INDEX IF NOT EXISTS idx_st_rel_type ON st_relationships(type);
CREATE INDEX IF NOT EXISTS idx_st_files_indexed ON st_files(last_indexed);

CREATE TABLE IF NOT EXISTS st_meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
