INSERT OR IGNORE INTO `role_permissions` (`role_id`, `permission`, `created_at`) SELECT `role_id`, 'SET_COMMANDER', unixepoch() FROM `role_permissions` WHERE `permission` = 'MOVE_MEMBERS';
