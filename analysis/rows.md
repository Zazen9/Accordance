# SQLite and JSON reference

[Atlas](README.md) · [Data ownership](03-server.md) · [How to change storage](08-rebuild.md)

## Journal

Entries follow the [migration journal](../crates/server/migrations/meta/_journal.json). Follow the SQL for exact keys, defaults, constraints, indexes and backfills. Timestamps govern application order. The journal excludes the ledger itself and Rust startup tables for [ownership](../crates/server/src/db/ownership.rs) and [deferred deletion](../crates/server/src/db/account_deletion.rs).

| SQL | Journal time |
|---|---:|
| [0000_rich_jetstream](../crates/server/migrations/0000_rich_jetstream.sql) | 1769619685540 |
| [0001_strange_starjammers](../crates/server/migrations/0001_strange_starjammers.sql) | 1771530010367 |
| [0002_add_view_user_sensitive_data_to_owner](../crates/server/migrations/0002_add_view_user_sensitive_data_to_owner.sql) | 1771718400000 |
| [0003_polite_mach_iv](../crates/server/migrations/0003_polite_mach_iv.sql) | 1772243907890 |
| [0004_tense_crystal](../crates/server/migrations/0004_tense_crystal.sql) | 1772480756476 |
| [0005_normalize_user_identities](../crates/server/migrations/0005_normalize_user_identities.sql) | 1772730000000 |
| [0006_lowercase_remaining_identities](../crates/server/migrations/0006_lowercase_remaining_identities.sql) | 1772733600000 |
| [0007_overrated_carnage](../crates/server/migrations/0007_overrated_carnage.sql) | 1772897866100 |
| [0008_stiff_killmonger](../crates/server/migrations/0008_stiff_killmonger.sql) | 1773427281204 |
| [0009_third_thunderbolt](../crates/server/migrations/0009_third_thunderbolt.sql) | 1773685648905 |
| [0010_rename_execute_plugin_commands](../crates/server/migrations/0010_rename_execute_plugin_commands.sql) | 1774512000000 |
| [0011_soft_quentin_quire](../crates/server/migrations/0011_soft_quentin_quire.sql) | 1775219959496 |
| [0012_futuristic_skullbuster](../crates/server/migrations/0012_futuristic_skullbuster.sql) | 1775222119919 |
| [0013_amusing_stingray](../crates/server/migrations/0013_amusing_stingray.sql) | 1775396737105 |
| [0014_calm_dracula](../crates/server/migrations/0014_calm_dracula.sql) | 1778692740435 |
| [0015_brief_exiles](../crates/server/migrations/0015_brief_exiles.sql) | 1778880637581 |
| [0016_new_black_tom](../crates/server/migrations/0016_new_black_tom.sql) | 1778933632644 |
| [0017_banner_color_to_profile_color](../crates/server/migrations/0017_banner_color_to_profile_color.sql) | 1786049599269 |
| [0018_message_parent_reply_foreign_keys](../crates/server/migrations/0018_message_parent_reply_foreign_keys.sql) | 1786113655012 |
| [0019_messages_channel_parent_created_index](../crates/server/migrations/0019_messages_channel_parent_created_index.sql) | 1786137080287 |
| [0020_settings_single_row_index](../crates/server/migrations/0020_settings_single_row_index.sql) | 1786137098394 |
| [0021_activity_log_nullable_user](../crates/server/migrations/0021_activity_log_nullable_user.sql) | 1786150128999 |
| [0022_messages_parent_channel_id_index](../crates/server/migrations/0022_messages_parent_channel_id_index.sql) | 1786315702733 |
| [0023_users_token_version](../crates/server/migrations/0023_users_token_version.sql) | 1786316205977 |
| [0024_drop_redundant_indexes](../crates/server/migrations/0024_drop_redundant_indexes.sql) | 1786569272511 |
| [0025_read_state_marker_not_a_foreign_key](../crates/server/migrations/0025_read_state_marker_not_a_foreign_key.sql) | 1786614139014 |
| [0026_edited_by_not_a_cascade](../crates/server/migrations/0026_edited_by_not_a_cascade.sql) | 1787252858420 |
| [0027_users_oidc_sub](../crates/server/migrations/0027_users_oidc_sub.sql) | 1787787286199 |
| [0028_users_password_set](../crates/server/migrations/0028_users_password_set.sql) | 1787838956003 |
| [0029_oidc_flow_storage](../crates/server/migrations/0029_oidc_flow_storage.sql) | 1788122361469 |
| [0030_plugin_data_version](../crates/server/migrations/0030_plugin_data_version.sql) | 1788219275550 |
| [0031_plugin_capability_permissions](../crates/server/migrations/0031_plugin_capability_permissions.sql) | 1788254089571 |
| [0032_files_plugin_owner](../crates/server/migrations/0032_files_plugin_owner.sql) | 1788286981185 |
| [0033_plugin_user_data](../crates/server/migrations/0033_plugin_user_data.sql) | 1788303109853 |
| [0034_plugin_reactions](../crates/server/migrations/0034_plugin_reactions.sql) | 1788303909961 |
| [0035_grant_send_voice_reaction](../crates/server/migrations/0035_grant_send_voice_reaction.sql) | 1788517601742 |
| [0036_plugin_storage](../crates/server/migrations/0036_plugin_storage.sql) | 1791932955854 |
| [0037_plugin_message_components](../crates/server/migrations/0037_plugin_message_components.sql) | 1792007744877 |
| [0038_threads_and_dm_close](../crates/server/migrations/0038_threads_and_dm_close.sql) | 1792174265715 |
| [0039_grant_set_profile_image](../crates/server/migrations/0039_grant_set_profile_image.sql) | 1793216525337 |
| [0040_settings_rate_limiters](../crates/server/migrations/0040_settings_rate_limiters.sql) | 1793752183410 |
| [0041_typical_naoko](../crates/server/migrations/0041_typical_naoko.sql) | 1795180868792 |
| [0042_settings_media_proxy_link_previews](../crates/server/migrations/0042_settings_media_proxy_link_previews.sql) | 1795196843687 |
| [0043_metrics](../crates/server/migrations/0043_metrics.sql) | 1795545922783 |
| [0044_settings_signed_urls_include_assets](../crates/server/migrations/0044_settings_signed_urls_include_assets.sql) | 1795548569326 |
| [0045_presence_mode](../crates/server/migrations/0045_presence_mode.sql) | 1796400000000 |
| [0046_grant_set_commander](../crates/server/migrations/0046_grant_set_commander.sql) | 1796500000000 |
| [0047_soundboard_items](../crates/server/migrations/0047_soundboard_items.sql) | 1796600000000 |
| [0048_one_reaction_per_member](../crates/server/migrations/0048_one_reaction_per_member.sql) | 1796700000000 |

## Row projections

The 28 mappings below reproduce [schema.json](../crates/server/schema.json) names and conversion kinds for [schema.rs](../crates/server/src/schema.rs). They describe conversion, **never permission to return a field**. Endpoints can omit, rename or enrich fields. These mappings cover only part of the physical schema. For instance [0045](../crates/server/migrations/0045_presence_mode.sql) adds presence mode and [0047](../crates/server/migrations/0047_soundboard_items.sql) defines separate preset or PCM storage. Check the SQL and direct queries as well as these projections.

### activity_log

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| user_id | userId | number |
| type | type | string |
| details | details | json |
| ip | ip | string |
| created_at | createdAt | number |

### categories

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| name | name | string |
| position | position | number |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### channel_read_states

| SQL column | Row key | Kind |
|---|---|---|
| user_id | userId | number |
| channel_id | channelId | number |
| last_read_message_id | lastReadMessageId | number |
| last_read_at | lastReadAt | number |

### channel_role_permissions

| SQL column | Row key | Kind |
|---|---|---|
| channel_id | channelId | number |
| role_id | roleId | number |
| permission | permission | string |
| allow | allow | boolean |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### channel_user_permissions

| SQL column | Row key | Kind |
|---|---|---|
| channel_id | channelId | number |
| user_id | userId | number |
| permission | permission | string |
| allow | allow | boolean |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### channels

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| type | type | string |
| name | name | string |
| topic | topic | string |
| private | private | boolean |
| is_dm_channel | isDm | boolean |
| position | position | number |
| category_id | categoryId | number |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### direct_messages

| SQL column | Row key | Kind |
|---|---|---|
| channel_id | channelId | number |
| user_one_id | userOneId | number |
| user_two_id | userTwoId | number |
| user_one_closed_at | userOneClosedAt | number |
| user_two_closed_at | userTwoClosedAt | number |
| created_at | createdAt | number |

### emojis

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| name | name | string |
| file_id | fileId | number |
| user_id | userId | number |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### files

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| name | name | string |
| original_name | originalName | string |
| md5 | md5 | string |
| user_id | userId | number |
| plugin_id | pluginId | string |
| size | size | number |
| mime_type | mimeType | string |
| extension | extension | string |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### invites

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| code | code | string |
| creator_id | creatorId | number |
| role_id | roleId | number |
| max_uses | maxUses | number |
| uses | uses | number |
| expires_at | expiresAt | number |
| created_at | createdAt | number |

### logins

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| user_id | userId | number |
| user_agent | userAgent | string |
| os | os | string |
| device | device | string |
| ip | ip | string |
| hostname | hostname | string |
| city | city | string |
| region | region | string |
| country | country | string |
| loc | loc | string |
| org | org | string |
| postal | postal | string |
| timezone | timezone | string |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### message_files

| SQL column | Row key | Kind |
|---|---|---|
| message_id | messageId | number |
| file_id | fileId | number |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### message_reactions

| SQL column | Row key | Kind |
|---|---|---|
| message_id | messageId | number |
| user_id | userId | number |
| plugin_id | pluginId | string |
| emoji | emoji | string |
| file_id | fileId | number |
| created_at | createdAt | number |

### messages

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| content | content | string |
| user_id | userId | number |
| plugin_id | pluginId | string |
| plugin_components | pluginComponents | json |
| channel_id | channelId | number |
| parent_message_id | parentMessageId | number |
| reply_to_message_id | replyToMessageId | number |
| editable | editable | boolean |
| metadata | metadata | json |
| created_at | createdAt | number |
| updated_at | updatedAt | number |
| pinned | pinned | boolean |
| pinned_at | pinnedAt | number |
| pinned_by | pinnedBy | number |
| edited_at | editedAt | number |
| edited_by | editedBy | number |

### metrics_samples

| SQL column | Row key | Kind |
|---|---|---|
| timestamp | timestamp | number |
| cpu | cpu | number |
| memory | memory | number |
| system_cpu | systemCpu | number |
| system_memory_used | systemMemoryUsed | number |
| system_memory_total | systemMemoryTotal | number |
| worker_cpu | workerCpu | number |
| worker_memory | workerMemory | number |
| voice_rx | voiceRx | number |
| voice_tx | voiceTx | number |
| online_users | onlineUsers | number |
| voice_users | voiceUsers | number |
| voice_producers | voiceProducers | number |
| voice_consumers | voiceConsumers | number |
| event_loop_lag | eventLoopLag | number |

### oidc_handoffs

| SQL column | Row key | Kind |
|---|---|---|
| code | code | string |
| token | token | string |
| state | state | string |
| expires_at | expiresAt | number |

### oidc_transactions

| SQL column | Row key | Kind |
|---|---|---|
| state | state | string |
| nonce | nonce | string |
| code_verifier | codeVerifier | string |
| redirect_uri | redirectUri | string |
| expires_at | expiresAt | number |

### plugin_capabilities

| SQL column | Row key | Kind |
|---|---|---|
| plugin_id | pluginId | string |
| type | type | string |
| name | name | string |
| mode | mode | string |
| updated_at | updatedAt | number |

### plugin_capability_roles

| SQL column | Row key | Kind |
|---|---|---|
| plugin_id | pluginId | string |
| type | type | string |
| name | name | string |
| role_id | roleId | number |
| created_at | createdAt | number |

### plugin_data

| SQL column | Row key | Kind |
|---|---|---|
| plugin_id | pluginId | string |
| enabled | enabled | boolean |
| settings | settings | json |
| version | version | string |

### plugin_storage

| SQL column | Row key | Kind |
|---|---|---|
| plugin_id | pluginId | string |
| key | key | string |
| value | value | json |
| updated_at | updatedAt | number |

### plugin_user_data

| SQL column | Row key | Kind |
|---|---|---|
| plugin_id | pluginId | string |
| user_id | userId | number |
| data | data | json |
| updated_at | updatedAt | number |

### role_permissions

| SQL column | Row key | Kind |
|---|---|---|
| role_id | roleId | number |
| permission | permission | string |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### roles

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| name | name | string |
| color | color | string |
| is_persistent | isPersistent | boolean |
| is_default | isDefault | boolean |
| storage_quota_override_enabled | storageQuotaOverrideEnabled | boolean |
| storage_space_quota | storageSpaceQuota | number |
| created_at | createdAt | number |
| updated_at | updatedAt | number |

### settings

| SQL column | Row key | Kind |
|---|---|---|
| name | name | string |
| description | description | string |
| password | password | string |
| only_ask_for_password_on_first_join | onlyAskForPasswordOnFirstJoin | boolean |
| server_id | serverId | string |
| secret_token | secretToken | string |
| logo_id | logoId | number |
| allow_new_users | allowNewUsers | boolean |
| direct_messages_enabled | directMessagesEnabled | boolean |
| storage_uploads_enabled | storageUploadEnabled | boolean |
| storage_quota | storageQuota | number |
| storage_upload_max_file_size | storageUploadMaxFileSize | number |
| storage_max_avatar_size | storageMaxAvatarSize | number |
| storage_max_banner_size | storageMaxBannerSize | number |
| storage_max_files_per_message | storageMaxFilesPerMessage | number |
| storage_file_sharing_in_direct_messages | storageFileSharingInDirectMessages | boolean |
| storage_space_quota_by_user | storageSpaceQuotaByUser | number |
| storage_overflow_action | storageOverflowAction | string |
| enable_plugins | enablePlugins | boolean |
| enable_search | enableSearch | boolean |
| enable_link_previews | enableLinkPreviews | boolean |
| metrics_enabled | metricsEnabled | boolean |
| web_rtc_simulcast_enabled | webRtcSimulcastEnabled | boolean |
| show_welcome_dialog | showWelcomeDialog | boolean |
| storage_signed_urls_enabled | storageSignedUrlsEnabled | boolean |
| storage_signed_urls_ttl_seconds | storageSignedUrlsTtlSeconds | number |
| storage_signed_urls_include_assets | storageSignedUrlsIncludeAssets | boolean |
| storage_image_optimization_enabled | storageImageOptimizationEnabled | boolean |
| storage_image_optimization_quality | storageImageOptimizationQuality | number |
| storage_media_proxy_enabled | storageMediaProxyEnabled | boolean |
| storage_media_proxy_max_size | storageMediaProxyMaxSize | number |
| storage_media_proxy_timeout_seconds | storageMediaProxyTimeoutSeconds | number |
| storage_media_proxy_cache_seconds | storageMediaProxyCacheSeconds | number |
| storage_media_proxy_max_redirects | storageMediaProxyMaxRedirects | number |
| rate_limiters | rateLimiters | json |
| server_wizard_completed | serverWizardCompleted | boolean |

### thread_followers

| SQL column | Row key | Kind |
|---|---|---|
| user_id | userId | number |
| parent_message_id | parentMessageId | number |
| last_read_message_id | lastReadMessageId | number |
| has_unread_mention | hasUnreadMention | boolean |
| last_reply_at | lastReplyAt | number |
| created_at | createdAt | number |

### user_roles

| SQL column | Row key | Kind |
|---|---|---|
| user_id | userId | number |
| role_id | roleId | number |
| created_at | createdAt | number |

### users

| SQL column | Row key | Kind |
|---|---|---|
| id | id | number |
| identity | identity | string |
| password | password | string |
| name | name | string |
| avatar_id | avatarId | number |
| banner_id | bannerId | number |
| bio | bio | string |
| banned | banned | boolean |
| ban_reason | banReason | string |
| banned_at | bannedAt | number |
| token_version | tokenVersion | number |
| oidc_sub | oidcSub | string |
| oidc_issuer | oidcIssuer | string |
| password_set | passwordSet | boolean |
| profile_color | profileColor | string |
| last_login_at | lastLoginAt | number |
| created_at | createdAt | number |
| updated_at | updatedAt | number |
