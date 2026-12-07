ALTER TABLE image_record ADD COLUMN photos_asset_id TEXT;
ALTER TABLE image_record ADD COLUMN last_committed_hash TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS idx_image_record_photos_asset_id
    ON image_record(photos_asset_id)
    WHERE photos_asset_id IS NOT NULL;
