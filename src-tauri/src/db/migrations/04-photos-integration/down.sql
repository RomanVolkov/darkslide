DROP INDEX IF EXISTS idx_image_record_photos_asset_id;
ALTER TABLE image_record DROP COLUMN last_committed_hash;
ALTER TABLE image_record DROP COLUMN photos_asset_id;
