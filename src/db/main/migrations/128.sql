-- Let admins and roots post comments for a nominal fee. The normal comment
-- paywall price still applies to everyone else; the quote endpoint and the
-- invoice created when ordering a comment both pick the admin price for a
-- bearer token whose effective roles include admin or root.
ALTER TABLE conf ADD COLUMN paywall_add_element_comment_admin_price_sat INTEGER NOT NULL DEFAULT 1;
