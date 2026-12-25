-- Quick PIN sign-in on the shop PC: each user may set a 4-6 digit PIN
-- (argon2 hash) instead of typing email+password every time. Failed
-- attempts lock PIN sign-in temporarily; password sign-in always works.
ALTER TABLE users ADD COLUMN IF NOT EXISTS pin_hash text;
ALTER TABLE users ADD COLUMN IF NOT EXISTS pin_attempts integer NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN IF NOT EXISTS pin_locked_until timestamptz;
