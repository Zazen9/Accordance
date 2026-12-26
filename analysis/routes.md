# WebSocket procedure and event index

[Atlas](README.md) · [Session lifecycle](02-session.md) · [Chat](04-chat.md) · [Calls](05-calls.md)

The [server dispatcher](../crates/server/src/trpc/routes.rs) declares **99 calls** including the two pre-join queries, and **49 subscriptions**. Click a path for its dispatch site. Method comes from the method allowlist or pre-join match. The last column locates the first matching string in the Rust client wrappers, including category and channel change templates. A dash means no match there. A wrapper alone does not establish UI support or a successful round trip.

For request fields, follow the dispatch arm into its input type or manual parser. Compare [client types](../crates/accordance-api/src/types.rs) and [administration](../crates/accordance-api/src/admin.rs) with the handler's JSON. Subscriptions also pass the [delivery filter](../crates/server/src/trpc/routes.rs#L919). “All” means untargeted events on joined sessions. User targets may include several recipients. Room follows current membership, connection follows a specific socket. Some topics are reserved for compatibility.

## categories

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [categories.add](../crates/server/src/trpc/routes.rs#L661) | mutation | — | [create_category](../crates/accordance-api/src/admin.rs#L323) |
| [categories.delete](../crates/server/src/trpc/routes.rs#L667) | mutation | — | [delete_category](../crates/accordance-api/src/admin.rs#L341) |
| [categories.get](../crates/server/src/trpc/routes.rs#L673) | query | — | — |
| [categories.reorder](../crates/server/src/trpc/routes.rs#L670) | mutation | — | [reorder_categories](../crates/accordance-api/src/admin.rs#L351) |
| [categories.update](../crates/server/src/trpc/routes.rs#L664) | mutation | — | [rename_category](../crates/accordance-api/src/admin.rs#L330) |
| [categories.onCreate](../crates/server/src/trpc/routes.rs#L816) | all | CATEGORY_CREATE | [on_category_change](../crates/accordance-api/src/lib.rs#L374) |
| [categories.onDelete](../crates/server/src/trpc/routes.rs#L818) | all | CATEGORY_DELETE | [on_category_change](../crates/accordance-api/src/lib.rs#L374) |
| [categories.onUpdate](../crates/server/src/trpc/routes.rs#L817) | all | CATEGORY_UPDATE | [on_category_change](../crates/accordance-api/src/lib.rs#L374) |

## channels

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [channels.add](../crates/server/src/trpc/routes.rs#L641) | mutation | — | [create_channel](../crates/accordance-api/src/admin.rs#L268) |
| [channels.delete](../crates/server/src/trpc/routes.rs#L645) | mutation | — | [delete_channel](../crates/accordance-api/src/admin.rs#L300) |
| [channels.deletePermissions](../crates/server/src/trpc/routes.rs#L658) | mutation | — | [remove_channel_permissions](../crates/accordance-api/src/admin.rs#L254) |
| [channels.get](../crates/server/src/trpc/routes.rs#L649) | query | — | — |
| [channels.getPermissions](../crates/server/src/trpc/routes.rs#L652) | query | — | [channel_permissions](../crates/accordance-api/src/admin.rs#L216) |
| [channels.markAsRead](../crates/server/src/trpc/routes.rs#L701) | mutation | — | [mark_channel_read](../crates/accordance-api/src/lib.rs#L320) |
| [channels.reorder](../crates/server/src/trpc/routes.rs#L646) | mutation | — | [reorder_channels](../crates/accordance-api/src/admin.rs#L313) |
| [channels.update](../crates/server/src/trpc/routes.rs#L644) | mutation | — | [update_channel](../crates/accordance-api/src/admin.rs#L293) |
| [channels.updatePermissions](../crates/server/src/trpc/routes.rs#L655) | mutation | — | [set_channel_permissions](../crates/accordance-api/src/admin.rs#L242) |
| [channels.onCreate](../crates/server/src/trpc/routes.rs#L819) | user | CHANNEL_CREATE | [on_channel_change](../crates/accordance-api/src/lib.rs#L368) |
| [channels.onDelete](../crates/server/src/trpc/routes.rs#L821) | user | CHANNEL_DELETE | [on_channel_change](../crates/accordance-api/src/lib.rs#L368) |
| [channels.onPermissionsUpdate](../crates/server/src/trpc/routes.rs#L822) | user | CHANNEL_PERMISSIONS_UPDATE | — |
| [channels.onReadStateDelta](../crates/server/src/trpc/routes.rs#L824) | user | CHANNEL_READ_STATES_DELTA | — |
| [channels.onReadStateUpdate](../crates/server/src/trpc/routes.rs#L823) | user | CHANNEL_READ_STATES_UPDATE | [on_read_state_updated](../crates/accordance-api/src/lib.rs#L315) |
| [channels.onUpdate](../crates/server/src/trpc/routes.rs#L820) | user | CHANNEL_UPDATE | [on_channel_change](../crates/accordance-api/src/lib.rs#L368) |

## dms

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [dms.close](../crates/server/src/trpc/routes.rs#L792) | mutation | — | — |
| [dms.open](../crates/server/src/trpc/routes.rs#L800) | mutation | — | [open_direct_message](../crates/accordance-api/src/lib.rs#L304) |
| [dms.onConversationUpdate](../crates/server/src/trpc/routes.rs#L825) | user | DM_CONVERSATION_UPDATE | [on_direct_message](../crates/accordance-api/src/lib.rs#L310) |

## emojis

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [emojis.add](../crates/server/src/trpc/routes.rs#L769) | mutation | — | [add_emoji](../crates/accordance-api/src/admin.rs#L375) |
| [emojis.delete](../crates/server/src/trpc/routes.rs#L771) | mutation | — | [delete_emoji](../crates/accordance-api/src/admin.rs#L394) |
| [emojis.getAll](../crates/server/src/trpc/routes.rs#L767) | query | — | [emojis](../crates/accordance-api/src/admin.rs#L366) |
| [emojis.getForReactions](../crates/server/src/trpc/routes.rs#L768) | query | — | [reaction_emojis](../crates/accordance-api/src/lib.rs#L505) |
| [emojis.update](../crates/server/src/trpc/routes.rs#L770) | mutation | — | [rename_emoji](../crates/accordance-api/src/admin.rs#L385) |
| [emojis.onCreate](../crates/server/src/trpc/routes.rs#L826) | all | EMOJI_CREATE | — |
| [emojis.onDelete](../crates/server/src/trpc/routes.rs#L828) | all | EMOJI_DELETE | — |
| [emojis.onUpdate](../crates/server/src/trpc/routes.rs#L827) | all | EMOJI_UPDATE | — |

## files

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [files.delete](../crates/server/src/trpc/routes.rs#L793) | mutation | — | [delete_attachment](../crates/accordance-api/src/lib.rs#L522) |
| [files.deleteTemporary](../crates/server/src/trpc/routes.rs#L794) | mutation | — | — |
| [files.refreshTokens](../crates/server/src/trpc/routes.rs#L797) | mutation | — | — |

## invites

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [invites.add](../crates/server/src/trpc/routes.rs#L637) | mutation | — | [create_invite](../crates/accordance-api/src/admin.rs#L525) |
| [invites.delete](../crates/server/src/trpc/routes.rs#L638) | mutation | — | [delete_invite](../crates/accordance-api/src/admin.rs#L532) |
| [invites.getAll](../crates/server/src/trpc/routes.rs#L639) | query | — | [invites](../crates/accordance-api/src/admin.rs#L520) |

## messages

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [messages.delete](../crates/server/src/trpc/routes.rs#L686) | mutation | — | [delete_message](../crates/accordance-api/src/lib.rs#L517) |
| [messages.edit](../crates/server/src/trpc/routes.rs#L685) | mutation | — | [edit_message](../crates/accordance-api/src/lib.rs#L510) |
| [messages.get](../crates/server/src/trpc/routes.rs#L676) | query | — | [messages](../crates/accordance-api/src/lib.rs#L384) |
| [messages.getOne](../crates/server/src/trpc/routes.rs#L692) | query | — | [message](../crates/accordance-api/src/lib.rs#L398) |
| [messages.getPinned](../crates/server/src/trpc/routes.rs#L695) | query | — | [pinned_messages](../crates/accordance-api/src/lib.rs#L419) |
| [messages.getThread](../crates/server/src/trpc/routes.rs#L698) | query | — | — |
| [messages.search](../crates/server/src/trpc/routes.rs#L679) | query | — | [search_messages](../crates/accordance-api/src/lib.rs#L392) |
| [messages.send](../crates/server/src/trpc/routes.rs#L682) | mutation | — | [send_message](../crates/accordance-api/src/lib.rs#L443) |
| [messages.signalTyping](../crates/server/src/trpc/routes.rs#L691) | mutation | — | — |
| [messages.togglePin](../crates/server/src/trpc/routes.rs#L690) | mutation | — | [toggle_pin](../crates/accordance-api/src/lib.rs#L428) |
| [messages.toggleReaction](../crates/server/src/trpc/routes.rs#L687) | mutation | — | [toggle_reaction](../crates/accordance-api/src/lib.rs#L498) |
| [messages.onDelete](../crates/server/src/trpc/routes.rs#L831) | user | MESSAGE_DELETE | [on_message_deleted](../crates/accordance-api/src/lib.rs#L493) |
| [messages.onNew](../crates/server/src/trpc/routes.rs#L829) | user | NEW_MESSAGE | [on_new_message](../crates/accordance-api/src/lib.rs#L485) |
| [messages.onThreadReplyCountUpdate](../crates/server/src/trpc/routes.rs#L833) | user | THREAD_REPLY_COUNT_UPDATE | — |
| [messages.onTyping](../crates/server/src/trpc/routes.rs#L832) | user | MESSAGE_TYPING | — |
| [messages.onUpdate](../crates/server/src/trpc/routes.rs#L830) | user | MESSAGE_UPDATE | [on_message_updated](../crates/accordance-api/src/lib.rs#L489) |

## others

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [others.changeLogo](../crates/server/src/trpc/routes.rs#L804) | mutation | — | [change_logo](../crates/accordance-api/src/lib.rs#L472) |
| [others.getRateLimits](../crates/server/src/trpc/routes.rs#L772) | query | — | — |
| [others.getSettings](../crates/server/src/trpc/routes.rs#L773) | query | — | [get_settings](../crates/accordance-api/src/admin.rs#L538) |
| [others.getStorageSettings](../crates/server/src/trpc/routes.rs#L778) | query | — | [storage_overview](../crates/accordance-api/src/admin.rs#L360) |
| [others.handshake](../crates/server/src/trpc/routes.rs#L516) | query | — | [handshake](../crates/accordance-api/src/lib.rs#L240) |
| [others.joinServer](../crates/server/src/trpc/routes.rs#L520) | query | — | [join_server](../crates/accordance-api/src/lib.rs#L260) |
| [others.updateRateLimits](../crates/server/src/trpc/routes.rs#L781) | mutation | — | — |
| [others.updateServer](../crates/server/src/trpc/routes.rs#L774) | mutation | — | — |
| [others.updateSettings](../crates/server/src/trpc/routes.rs#L803) | mutation | — | [update_server_name](../crates/accordance-api/src/lib.rs#L457) |
| [others.useSecretToken](../crates/server/src/trpc/routes.rs#L775) | mutation | — | [claim_ownership](../crates/accordance-api/src/lib.rs#L232) |
| [others.onServerSettingsUpdate](../crates/server/src/trpc/routes.rs#L834) | all | SERVER_SETTINGS_UPDATE | [on_server_settings_update](../crates/accordance-api/src/lib.rs#L481) |

## plugins

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [plugins.onCapabilityAccessChange](../crates/server/src/trpc/routes.rs#L835) | all | PLUGIN_CAPABILITY_ACCESS_CHANGE | — |
| [plugins.onCommandsChange](../crates/server/src/trpc/routes.rs#L836) | all | PLUGIN_COMMANDS_CHANGE | — |
| [plugins.onComponentsChange](../crates/server/src/trpc/routes.rs#L837) | all | PLUGIN_COMPONENTS_CHANGE | — |
| [plugins.onEphemeralResponse](../crates/server/src/trpc/routes.rs#L840) | user | PLUGIN_EPHEMERAL_RESPONSE | — |
| [plugins.onMetadataChange](../crates/server/src/trpc/routes.rs#L838) | all | PLUGIN_METADATA_CHANGE | — |
| [plugins.onPush](../crates/server/src/trpc/routes.rs#L839) | user | PLUGIN_PUSH | — |

## roles

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [roles.add](../crates/server/src/trpc/routes.rs#L783) | mutation | — | [create_role](../crates/accordance-api/src/admin.rs#L476) |
| [roles.delete](../crates/server/src/trpc/routes.rs#L785) | mutation | — | [delete_role](../crates/accordance-api/src/admin.rs#L488) |
| [roles.getAll](../crates/server/src/trpc/routes.rs#L782) | query | — | [roles](../crates/accordance-api/src/admin.rs#L471) |
| [roles.setDefault](../crates/server/src/trpc/routes.rs#L786) | mutation | — | [set_default_role](../crates/accordance-api/src/admin.rs#L495) |
| [roles.update](../crates/server/src/trpc/routes.rs#L784) | mutation | — | [update_role](../crates/accordance-api/src/admin.rs#L481) |
| [roles.onCreate](../crates/server/src/trpc/routes.rs#L841) | all | ROLE_CREATE | — |
| [roles.onDelete](../crates/server/src/trpc/routes.rs#L843) | all | ROLE_DELETE | — |
| [roles.onUpdate](../crates/server/src/trpc/routes.rs#L842) | all | ROLE_UPDATE | — |

## soundboard

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [soundboard.audio](../crates/server/src/trpc/routes.rs#L762) | query | — | [soundboard_audio](../crates/accordance-api/src/lib.rs#L761) |
| [soundboard.delete](../crates/server/src/trpc/routes.rs#L766) | mutation | — | [delete_soundboard_item](../crates/accordance-api/src/lib.rs#L751) |
| [soundboard.list](../crates/server/src/trpc/routes.rs#L761) | query | — | [soundboard_items](../crates/accordance-api/src/lib.rs#L732) |
| [soundboard.save](../crates/server/src/trpc/routes.rs#L765) | mutation | — | [save_soundboard_item](../crates/accordance-api/src/lib.rs#L744) |

## threads

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [threads.getFollowed](../crates/server/src/trpc/routes.rs#L704) | query | — | — |
| [threads.markAsRead](../crates/server/src/trpc/routes.rs#L708) | mutation | — | — |
| [threads.setFollow](../crates/server/src/trpc/routes.rs#L707) | mutation | — | — |
| [threads.onFollowUpdate](../crates/server/src/trpc/routes.rs#L844) | user | THREAD_FOLLOW_UPDATE | — |

## users

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [users.addRole](../crates/server/src/trpc/routes.rs#L790) | mutation | — | [set_member_role](../crates/accordance-api/src/admin.rs#L508) |
| [users.ban](../crates/server/src/trpc/routes.rs#L631) | mutation | — | [remove_member](../crates/accordance-api/src/admin.rs#L437) |
| [users.changeAvatar](../crates/server/src/trpc/routes.rs#L755) | mutation | — | [change_profile_image](../crates/accordance-api/src/lib.rs#L218) |
| [users.changeBanner](../crates/server/src/trpc/routes.rs#L758) | mutation | — | [change_profile_image](../crates/accordance-api/src/lib.rs#L216) |
| [users.delete](../crates/server/src/trpc/routes.rs#L634) | mutation | — | [delete_member](../crates/accordance-api/src/admin.rs#L453) |
| [users.deleteOwn](../crates/server/src/trpc/routes.rs#L634) | mutation | — | — |
| [users.disconnectOwnSession](../crates/server/src/trpc/routes.rs#L630) | mutation | — | — |
| [users.disconnectSession](../crates/server/src/trpc/routes.rs#L629) | mutation | — | [disconnect_member_session](../crates/accordance-api/src/admin.rs#L421) |
| [users.getAll](../crates/server/src/trpc/routes.rs#L619) | query | — | [admin_members](../crates/accordance-api/src/admin.rs#L400) |
| [users.getInfo](../crates/server/src/trpc/routes.rs#L626) | query | — | — |
| [users.getOwnSessions](../crates/server/src/trpc/routes.rs#L628) | query | — | — |
| [users.getSessions](../crates/server/src/trpc/routes.rs#L627) | query | — | [member_sessions](../crates/accordance-api/src/admin.rs#L405) |
| [users.kick](../crates/server/src/trpc/routes.rs#L631) | mutation | — | [remove_member](../crates/accordance-api/src/admin.rs#L437) |
| [users.memberActivity](../crates/server/src/trpc/routes.rs#L532) | mutation | — | [member_activity](../crates/accordance-api/src/lib.rs#L346) |
| [users.memberPresence](../crates/server/src/trpc/routes.rs#L532) | mutation | — | [member_presence](../crates/accordance-api/src/lib.rs#L332) |
| [users.removeRole](../crates/server/src/trpc/routes.rs#L791) | mutation | — | [set_member_role](../crates/accordance-api/src/admin.rs#L510) |
| [users.renewToken](../crates/server/src/trpc/routes.rs#L640) | mutation | — | [renew_token](../crates/accordance-api/src/lib.rs#L164) |
| [users.transferOwnership](../crates/server/src/trpc/routes.rs#L787) | mutation | — | [transfer_ownership](../crates/accordance-api/src/admin.rs#L463) |
| [users.unban](../crates/server/src/trpc/routes.rs#L631) | mutation | — | [unban_member](../crates/accordance-api/src/admin.rs#L444) |
| [users.update](../crates/server/src/trpc/routes.rs#L751) | mutation | — | [update_display_name](../crates/accordance-api/src/lib.rs#L204) |
| [users.updatePassword](../crates/server/src/trpc/routes.rs#L752) | mutation | — | — |
| [users.onCreate](../crates/server/src/trpc/routes.rs#L847) | all | USER_CREATE | [on_member_created](../crates/accordance-api/src/lib.rs#L353) |
| [users.onDelete](../crates/server/src/trpc/routes.rs#L849) | all | USER_DELETE | [on_member_deleted](../crates/accordance-api/src/lib.rs#L361) |
| [users.onJoin](../crates/server/src/trpc/routes.rs#L845) | all | USER_JOIN | — |
| [users.onLeave](../crates/server/src/trpc/routes.rs#L846) | all | USER_LEAVE | — |
| [users.onUpdate](../crates/server/src/trpc/routes.rs#L848) | all | USER_UPDATE | [on_member_updated](../crates/accordance-api/src/lib.rs#L357) |

## voice

| Path | Method or audience | Event constant | Client wrapper |
|---|---|---|---|
| [voice.closeProducer](../crates/server/src/trpc/routes.rs#L732) | mutation | — | [close_producer](../crates/accordance-api/src/lib.rs#L654) |
| [voice.connectConsumerTransport](../crates/server/src/trpc/routes.rs#L722) | mutation | — | [connect_consumer_transport](../crates/accordance-api/src/lib.rs#L666) |
| [voice.connectProducerTransport](../crates/server/src/trpc/routes.rs#L719) | mutation | — | [connect_producer_transport](../crates/accordance-api/src/lib.rs#L628) |
| [voice.consume](../crates/server/src/trpc/routes.rs#L728) | mutation | — | [consume](../crates/accordance-api/src/lib.rs#L684) |
| [voice.createConsumerTransport](../crates/server/src/trpc/routes.rs#L716) | mutation | — | [create_consumer_transport](../crates/accordance-api/src/lib.rs#L660) |
| [voice.createProducerTransport](../crates/server/src/trpc/routes.rs#L713) | mutation | — | [create_producer_transport](../crates/accordance-api/src/lib.rs#L622) |
| [voice.getProducers](../crates/server/src/trpc/routes.rs#L731) | query | — | [get_producers](../crates/accordance-api/src/lib.rs#L673) |
| [voice.join](../crates/server/src/trpc/routes.rs#L711) | mutation | — | [join_voice_for_attempt](../crates/accordance-api/src/lib.rs#L293) |
| [voice.leave](../crates/server/src/trpc/routes.rs#L712) | mutation | — | [leave_voice](../crates/accordance-api/src/lib.rs#L617) |
| [voice.moveUser](../crates/server/src/trpc/routes.rs#L745) | mutation | — | — |
| [voice.playSoundboard](../crates/server/src/trpc/routes.rs#L746) | mutation | — | [play_soundboard](../crates/accordance-api/src/lib.rs#L727) |
| [voice.produce](../crates/server/src/trpc/routes.rs#L725) | mutation | — | [produce](../crates/accordance-api/src/lib.rs#L643) |
| [voice.ring](../crates/server/src/trpc/routes.rs#L749) | mutation | — | [ring_voice_member](../crates/accordance-api/src/lib.rs#L785) |
| [voice.sendReaction](../crates/server/src/trpc/routes.rs#L744) | mutation | — | — |
| [voice.setCommander](../crates/server/src/trpc/routes.rs#L750) | mutation | — | [set_voice_commander](../crates/accordance-api/src/lib.rs#L801) |
| [voice.setConsumerPaused](../crates/server/src/trpc/routes.rs#L738) | mutation | — | — |
| [voice.setConsumerQuality](../crates/server/src/trpc/routes.rs#L741) | mutation | — | — |
| [voice.updateState](../crates/server/src/trpc/routes.rs#L735) | mutation | — | [update_voice_state](../crates/accordance-api/src/lib.rs#L695) |
| [voice.onAddExternalStream](../crates/server/src/trpc/routes.rs#L858) | user | VOICE_ADD_EXTERNAL_STREAM | — |
| [voice.onChannelStateUpdate](../crates/server/src/trpc/routes.rs#L856) | user | VOICE_CHANNEL_STATE_UPDATE | — |
| [voice.onCommanderUpdate](../crates/server/src/trpc/routes.rs#L857) | user | VOICE_COMMANDER_UPDATE | [on_voice_commander](../crates/accordance-api/src/lib.rs#L809) |
| [voice.onJoin](../crates/server/src/trpc/routes.rs#L850) | user | USER_JOIN_VOICE | [on_user_join_voice](../crates/accordance-api/src/lib.rs#L711) |
| [voice.onLeave](../crates/server/src/trpc/routes.rs#L851) | user | USER_LEAVE_VOICE | [on_user_leave_voice](../crates/accordance-api/src/lib.rs#L719) |
| [voice.onMoved](../crates/server/src/trpc/routes.rs#L854) | user | USER_VOICE_MOVED | — |
| [voice.onNewProducer](../crates/server/src/trpc/routes.rs#L882) | room | VOICE_NEW_PRODUCER | [on_new_producer](../crates/accordance-api/src/lib.rs#L702) |
| [voice.onProducerClosed](../crates/server/src/trpc/routes.rs#L883) | room | VOICE_PRODUCER_CLOSED | [on_producer_closed](../crates/accordance-api/src/lib.rs#L707) |
| [voice.onReaction](../crates/server/src/trpc/routes.rs#L855) | user | USER_VOICE_REACTION | — |
| [voice.onRemoveExternalStream](../crates/server/src/trpc/routes.rs#L860) | user | VOICE_REMOVE_EXTERNAL_STREAM | — |
| [voice.onRing](../crates/server/src/trpc/routes.rs#L853) | user | VOICE_RING | [on_voice_ring](../crates/accordance-api/src/lib.rs#L790) |
| [voice.onSoundboard](../crates/server/src/trpc/routes.rs#L881) | room | VOICE_SOUNDBOARD | [on_voice_soundboard](../crates/accordance-api/src/lib.rs#L781) |
| [voice.onTakenOver](../crates/server/src/trpc/routes.rs#L870) | connection | VOICE_TAKEN_OVER | [on_voice_taken_over](../crates/accordance-api/src/lib.rs#L715) |
| [voice.onUpdateExternalStream](../crates/server/src/trpc/routes.rs#L859) | user | VOICE_UPDATE_EXTERNAL_STREAM | — |
| [voice.onUpdateState](../crates/server/src/trpc/routes.rs#L852) | user | USER_VOICE_STATE_UPDATE | [on_user_voice_state](../crates/accordance-api/src/lib.rs#L723) |
