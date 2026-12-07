CREATE TABLE IF NOT EXISTS st_symbolic_references (
  id TEXT PRIMARY KEY,
  from_id TEXT NOT NULL,
  target_name TEXT NOT NULL,
  target_kind TEXT NOT NULL CHECK (target_kind IN ('pou', 'type', 'any')),
  target_file TEXT,
  type TEXT NOT NULL,
  file_path TEXT NOT NULL,
  line INTEGER,
  metadata TEXT
);

CREATE INDEX IF NOT EXISTS idx_st_symbolic_name ON st_symbolic_references(target_name COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_st_symbolic_file ON st_symbolic_references(file_path);
CREATE INDEX IF NOT EXISTS idx_st_symbolic_from ON st_symbolic_references(from_id);
CREATE INDEX IF NOT EXISTS idx_st_symbolic_target_file ON st_symbolic_references(target_file);
CREATE INDEX IF NOT EXISTS idx_st_pous_name_nocase ON st_pous(name COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_st_types_name_nocase ON st_types(name COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_st_types_file ON st_types(file_path);
CREATE INDEX IF NOT EXISTS idx_st_rel_file ON st_relationships(file_path);
CREATE INDEX IF NOT EXISTS idx_st_variable_lists_file ON st_variable_lists(file_path);
CREATE INDEX IF NOT EXISTS idx_st_fields_file ON st_fields(file_path);
CREATE INDEX IF NOT EXISTS idx_st_fields_parent ON st_fields(parent_type_id);

CREATE TRIGGER IF NOT EXISTS trg_delete_pou_relationships
BEFORE DELETE ON st_pous
FOR EACH ROW
BEGIN
  DELETE FROM st_relationships WHERE to_id = OLD.id;
  DELETE FROM st_relationships WHERE from_id = OLD.id;
  DELETE FROM st_symbolic_references WHERE from_id = OLD.id;
END;

CREATE TRIGGER IF NOT EXISTS trg_delete_type_dependents
BEFORE DELETE ON st_types
FOR EACH ROW
BEGIN
  DELETE FROM st_fields WHERE parent_type_id = OLD.id;
  DELETE FROM st_symbolic_references WHERE from_id = OLD.id;
END;
