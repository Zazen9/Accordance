// signs the same test account into two servers that share a copy of one database (the
// reference TypeScript server and the Rust server), runs the same scenario on both and
// diffs every answer.
// usage: bun tools/server-compare/compare.ts <reference url> <rust url> [join|chat|threads|search|channels]
// - join: handshake, joinServer, renewToken (read only)
// - chat: also message history, an upload, sending a message with it, history again,
//   opening a DM and a few rejected requests (writes: use a fresh copy each run)
// - threads: a thread with a mention, edits, reactions, pins, typing, read markers and
//   deletes, and every event the account received meanwhile (writes, as chat)
// - search: matches, literal wildcard characters, attachments and DM exclusion (writes)
// - channels: management as owner and visibility as a member (writes; set the first account's owner role)
// - emojis: emoji management as owner, unique naming, a reaction with a server emoji,
//   and both accounts' emoji events (writes; owner as channels)
// - profiles: own profile, avatar and banner, and a password change that closes the
//   connection and replaces the sign-in (writes; the password is changed back)
// - voice: two accounts join a call, send and receive a stream (made-up RTP parameters),
//   change state, react, move and leave, with both accounts' voice events (writes;
//   owner as channels). Random media identifiers are normalized
// - roles: role management as owner, assignment changing a member's private-channel
//   access, and both accounts' role, user and channel events (writes; owner as channels)
// - settings: others.getSettings and others.getStorageSettings as owner and as a member
//   (read only; owner as channels). Disk usage that changes between calls is normalized
// - files: files.refreshTokens (disabled, validation, valid, forged, a member), files.delete
//   (keeping and removing the message), files.deleteTemporary and dms.close, with both
//   accounts' message, DM and read-state events (writes; owner as channels)
// - admin: activity log sources not covered elsewhere: a rate limit edit, invites
//   (created, used by a registration, deleted), a kick, an admin session disconnect, a
//   ban, an unban and an account deletion (writes; owner as channels). Compare the
//   activity_log tables afterwards with the scratchpad compare-activity.py
// - claim: others.updateServer, and others.useSecretToken with bad input, a wrong token,
//   a member claiming ownership and an owner claiming again, with both accounts' user
//   events (writes; owner as channels, and settings.secret_token set to
//   sha256('compare-secret') on both copies). Each account stays within the limit of two
//   attempts: a development reference build skips rate limits
// values that legitimately differ per call (handshake hashes, versions, tokens, signed
// link expiries, presence, timestamps of rows written during the run, temporary file
// ids and paths) are normalized before comparing

const [referenceUrl, rustUrl, scenario = 'join'] = process.argv.slice(2);

if (!referenceUrl || !rustUrl) {
  console.error('usage: compare.ts <reference url> <rust url> [join|chat|threads|search|channels]');
  process.exit(2);
}

const envText = await Bun.file(
  new URL('../dev-server.env.example', import.meta.url)
).text();
const env = Object.fromEntries(
  envText
    .split('\n')
    .filter((line) => line.includes('=') && !line.startsWith('#'))
    .map((line) => line.split('=').map((part) => part.trim()) as [string, string])
);
const identity = process.env.COMPARE_IDENTITY ?? env.ACCORDANCE_TEST_IDENTITY_1;
const password = process.env.COMPARE_PASSWORD ?? env.ACCORDANCE_TEST_PASSWORD_1;

type TCall = (method: string, path: string, input?: unknown) => Promise<any>;

const connect = async (base: string, loginIdentity = identity, loginPassword = password) => {
  const response = await fetch(`${base}/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ identity: loginIdentity, password: loginPassword })
  });
  const { token } = (await response.json()) as { token: string };
  // COMPARE_USER_AGENT: the user agent the socket sends, for the sign-in history
  const userAgent = process.env.COMPARE_USER_AGENT;
  const ws = userAgent
    ? new WebSocket(`${base.replace(/^http/, 'ws')}/?connectionParams=1`, { headers: { 'user-agent': userAgent } } as never)
    : new WebSocket(`${base.replace(/^http/, 'ws')}/?connectionParams=1`);
  let nextId = 1;
  const pending = new Map<number, (value: unknown) => void>();

  const events: Record<string, unknown[]> = {};
  const subscriptions = new Map<number, string>();

  ws.onmessage = (event) => {
    const text = String(event.data);
    if (text === 'PING' || text === 'PONG') return;
    const message = JSON.parse(text);
    const topic = subscriptions.get(message.id);

    if (topic && message.result?.type === 'data') {
      (events[topic] ??= []).push(message.result.data);
      return;
    }

    pending.get(message.id)?.(message);
  };

  await new Promise((resolve) => (ws.onopen = resolve));
  ws.send(JSON.stringify({ method: 'connectionParams', data: { token } }));

  const call: TCall = (method, path, input) =>
    new Promise((resolve) => {
      const id = nextId++;
      pending.set(id, resolve);
      ws.send(JSON.stringify({ id, method, params: { path, input } }));
    });

  // the subscription's own answer (started, or an error) goes to the caller
  const subscribe = (path: string) =>
    new Promise((resolve) => {
      const id = nextId++;
      subscriptions.set(id, path);
      pending.set(id, resolve);
      ws.send(JSON.stringify({ id, method: 'subscription', params: { path } }));
    });

  return { base, token, ws, call, subscribe, events };
};

const upload = async (base: string, token: string, name: string, bytes: Uint8Array) => {
  const response = await fetch(`${base}/upload`, {
    method: 'POST',
    headers: {
      'x-token': token,
      'x-file-name': encodeURIComponent(name),
      'content-length': String(bytes.byteLength)
    },
    body: bytes
  });

  return { status: response.status, body: await response.json() };
};

const run = async (base: string) => {
  const { token, ws, call, subscribe, events } = await connect(base);
  const results: Record<string, unknown> = {};
  const handshake = await call('query', 'others.handshake');

  results.handshake = handshake;
  const joined = await call('query', 'others.joinServer', {
    handshakeHash: handshake.result.data.handshakeHash
  });
  results.joinServer = joined;
  results.renewToken = await call('mutation', 'users.renewToken');

  if (scenario === 'channels') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      for (const topic of ['categories.onCreate', 'categories.onUpdate', 'categories.onDelete', 'channels.onCreate', 'channels.onUpdate', 'channels.onDelete', 'channels.onPermissionsUpdate']) {
        results[`owner ${topic}`] = await subscribe(topic);
        results[`member ${topic}`] = await member.subscribe(topic);
      }
      results.deniedCategoryAdd = await member.call('mutation', 'categories.add', { name: 'Denied' });
      results.categoryAdd = await call('mutation', 'categories.add', { name: 'Comparison category' });
      const categoryId = (results.categoryAdd as any).result?.data;
      if (typeof categoryId !== 'number') throw new Error('channels comparison requires an owner test account');
      results.categoryRename = await call('mutation', 'categories.update', { categoryId, name: 'Renamed category' });
      results.categoryGet = await call('query', 'categories.get', { categoryId });
      results.deniedChannelAdd = await member.call('mutation', 'channels.add', { categoryId, type: 'TEXT', name: 'Denied' });
      results.channelAdd = await call('mutation', 'channels.add', { categoryId, type: 'TEXT', name: 'Fixture channel' });
      const channelId = (results.channelAdd as any).result?.data;
      if (typeof channelId !== 'number') throw new Error('channel creation failed');
      results.voiceAdd = await call('mutation', 'channels.add', { categoryId, type: 'VOICE', name: 'Fixture voice' });
      results.deniedChannelGet = await member.call('query', 'channels.get', { channelId });
      results.deniedChannelUpdate = await member.call('mutation', 'channels.update', { channelId, name: 'Denied' });
      results.channelRename = await call('mutation', 'channels.update', { channelId, name: 'Renamed channel', topic: 'Temporary topic' });
      results.channelPrivate = await call('mutation', 'channels.update', { channelId, private: true, topic: null });
      results.hiddenHistory = await member.call('query', 'messages.get', { channelId });
      results.channelClear = await call('query', 'channels.get', { channelId });
      results.channelPublic = await call('mutation', 'channels.update', { channelId, private: false });
      results.visibleHistory = await member.call('query', 'messages.get', { channelId });
      results.emptyUpdate = await call('mutation', 'channels.update', { channelId });
      results.missingCategory = await call('mutation', 'channels.add', { categoryId: 99999, type: 'TEXT', name: 'Missing' });
      results.shortChannelName = await call('mutation', 'channels.update', { channelId, name: 'x' });
      results.longCategoryName = await call('mutation', 'categories.add', { name: 'a'.repeat(33) });
      results.invalidCategoryId = await call('query', 'categories.get', { categoryId: 0 });
      for (const denied of ['deniedCategoryAdd', 'deniedChannelAdd', 'deniedChannelGet', 'deniedChannelUpdate']) {
        if ((results[denied] as any).error?.data.code !== 'FORBIDDEN') {
          throw new Error(`expected owner-only operation to be denied: ${denied}`);
        }
      }
      await Bun.sleep(150);
      results.ownerEvents = events;
      results.memberEvents = member.events;
      if (member.events['channels.onDelete']?.[0] !== channelId ||
          member.events['channels.onUpdate']?.length !== 2 ||
          (results.hiddenHistory as any).error?.data.code !== 'FORBIDDEN' ||
          !(results.visibleHistory as any).result ||
          (results.channelClear as any).result?.data?.topic !== null) {
        throw new Error('expected a private access transition and topic clearing');
      }

      const destination = await call('mutation', 'categories.add', { name: 'Destination category' });
      const destinationId = destination.result.data;
      const sibling = await call('mutation', 'channels.add', { categoryId: destinationId, type: 'TEXT', name: 'Destination sibling' });
      const siblingId = sibling.result.data;
      const voiceId = (results.voiceAdd as any).result.data;
      const dmTarget = joined.result.data.users.find((user: { id: number }) =>
        user.id !== joined.result.data.ownUserId && user.id !== 1);
      const dm = await call('mutation', 'dms.open', { userId: dmTarget.id });
      const dmId = dm.result.data.channelId;
      const roleId = joined.result.data.roles.find((role: { isDefault: boolean }) => role.isDefault).id;
      results.privateForOverrides = await call('mutation', 'channels.update', { channelId, private: true });
      results.memberCannotManageOverrides = await member.call('query', 'channels.getPermissions', { channelId });
      results.roleGrant = await call('mutation', 'channels.updatePermissions', { channelId, roleId, permissions: ['VIEW_CHANNEL', 'SEND_MESSAGES'] });
      results.roleMayRead = await member.call('query', 'messages.get', { channelId });
      results.createDenyUser = await call('mutation', 'channels.updatePermissions', { channelId, userId: dmTarget.id, isCreate: true, permissions: ['VIEW_CHANNEL'] });
      results.userDenyBeatsRole = await member.call('query', 'messages.get', { channelId });
      results.overrideDetails = await call('query', 'channels.getPermissions', { channelId });
      results.clearUserOverride = await call('mutation', 'channels.deletePermissions', { channelId, userId: dmTarget.id });
      results.roleAppliesAgain = await member.call('query', 'messages.get', { channelId });
      results.clearRoleOverride = await call('mutation', 'channels.deletePermissions', { channelId, roleId });
      results.revokedHistory = await member.call('query', 'messages.get', { channelId });
      results.rejectDmOverrides = await call('query', 'channels.getPermissions', { channelId: dmId });
      results.rejectBothTargets = await call('mutation', 'channels.updatePermissions', { channelId, roleId, userId: dmTarget.id });
      results.publicAfterOverrides = await call('mutation', 'channels.update', { channelId, private: false });
      if (!(results.roleMayRead as any).result ||
          (results.userDenyBeatsRole as any).error?.data?.code !== 'FORBIDDEN' ||
          !(results.roleAppliesAgain as any).result ||
          (results.revokedHistory as any).error?.data?.code !== 'FORBIDDEN') {
        throw new Error('channel override precedence or revocation did not take effect');
      }
      results.deniedReorderCategories = await member.call('mutation', 'categories.reorder', { categoryIds: [destinationId] });
      results.deniedDeleteChannel = await member.call('mutation', 'channels.delete', { channelId });
      results.reorderCategories = await call('mutation', 'categories.reorder', { categoryIds: [destinationId, 99999, destinationId, categoryId] });
      results.firstCategory = await call('query', 'categories.get', { categoryId: destinationId });
      results.secondCategory = await call('query', 'categories.get', { categoryId });
      results.dmReorder = await call('mutation', 'channels.reorder', { categoryId: destinationId, channelIds: [dmId] });
      results.dmDelete = await call('mutation', 'channels.delete', { channelId: dmId });
      results.reorderChannels = await call('mutation', 'channels.reorder', {
        categoryId: destinationId, channelIds: [channelId, 99999, channelId]
      });
      results.movedChannel = await call('query', 'channels.get', { channelId });
      results.preservedSibling = await call('query', 'channels.get', { channelId: siblingId });
      results.deleteChannel = await call('mutation', 'channels.delete', { channelId: voiceId });
      results.deletedChannel = await call('query', 'channels.get', { channelId: voiceId });
      await call('mutation', 'messages.send', { channelId, content: '<p>Category cascade fixture</p>' });
      results.deleteCategory = await call('mutation', 'categories.delete', { categoryId: destinationId });
      results.deletedCategory = await call('query', 'categories.get', { categoryId: destinationId });
      results.cascadedChannel = await call('query', 'channels.get', { channelId });
      results.oversizeReorder = await call('mutation', 'channels.reorder', { categoryId, channelIds: Array(501).fill(voiceId) });
      await Bun.sleep(150);
      if ((results.movedChannel as any).result?.data?.position !== 1 ||
          (results.movedChannel as any).result?.data?.categoryId !== destinationId ||
          (results.preservedSibling as any).result?.data?.position !== 2 ||
          (results.cascadedChannel as any).error?.data?.code !== 'NOT_FOUND' ||
          !member.events['categories.onDelete']?.includes(destinationId) ||
          !member.events['channels.onDelete']?.includes(siblingId)) {
        throw new Error('expected reordering to preserve omitted channels and deletion to cascade');
      }
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'settings') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      results.getSettings = await call('query', 'others.getSettings');
      results.getStorageSettings = await call('query', 'others.getStorageSettings');
      results.getSettingsWithInput = await call('query', 'others.getSettings', { ignored: true });
      results.memberGetSettings = await member.call('query', 'others.getSettings');
      results.memberGetStorageSettings = await member.call('query', 'others.getStorageSettings');
      console.error(base, JSON.stringify((results.getStorageSettings as any).result?.data?.diskMetrics));
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'files') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      for (const topic of ['messages.onUpdate', 'messages.onDelete', 'dms.onConversationUpdate', 'channels.onReadStateUpdate']) {
        results[`owner ${topic}`] = await subscribe(topic);
        results[`member ${topic}`] = await member.subscribe(topic);
      }

      results.refreshDisabled = await call('mutation', 'files.refreshTokens', { files: [{ id: 1, token: 'x', expiresAt: 1 }] });
      results.refreshInvalid = await call('mutation', 'files.refreshTokens', {
        files: [{ id: 0, token: 't'.repeat(129), expiresAt: 1.5 }, 'x', { id: -1.5 }]
      });
      results.refreshNotArray = await call('mutation', 'files.refreshTokens', { files: 'x' });
      results.refreshTooMany = await call('mutation', 'files.refreshTokens', {
        files: Array.from({ length: 501 }, (_, i) => ({ id: i + 1, token: 'x', expiresAt: 1 }))
      });
      results.enableSigned = await call('mutation', 'others.updateSettings', { storageSignedUrlsEnabled: true });

      const bytes = (text: string) => new TextEncoder().encode(text);
      const fileA = (await upload(base, token, 'a.txt', bytes('file a'))).body.id;
      const fileB = (await upload(base, token, 'b.txt', bytes('file b'))).body.id;
      results.sendKeep = await call('mutation', 'messages.send', { channelId: 1, content: '<p>keep</p>', files: [fileA] });
      results.sendOnlyFile = await call('mutation', 'messages.send', { channelId: 1, content: '<p></p>', files: [fileB] });
      const history = await call('query', 'messages.get', { channelId: 1, limit: 2 });
      results.history = history;
      const sent = history.result?.data?.messages ?? [];
      const attachments = sent.flatMap((message: any) => message.files ?? []);
      if (attachments.length !== 2) throw new Error(`attachment setup failed on ${base}: ${JSON.stringify(history)}`);
      const signed = attachments.map((file: any) => ({ id: file.id, token: file._accessToken, expiresAt: file._accessTokenExpiresAt }));

      const refreshed = await call('mutation', 'files.refreshTokens', {
        files: [...signed, { ...signed[0], token: 'f'.repeat(64) }, { ...signed[1], expiresAt: signed[1].expiresAt + 1 }]
      });
      results.refresh = refreshed;
      results.memberRefresh = await member.call('mutation', 'files.refreshTokens', { files: signed });
      const fresh = refreshed.result?.data?.[0];
      const named = attachments.find((file: any) => file.id === fresh?.id);
      if (fresh && named) {
        const response = await fetch(`${base}/public/${encodeURIComponent(named.name)}?accessToken=${fresh.token}&expires=${fresh.expiresAt}`);
        results.refreshedLinkWorks = { status: response.status, body: await response.text() };
      }

      const [keep, onlyFile] = [...attachments].sort((a: any, b: any) => a.originalName.localeCompare(b.originalName));
      results.memberDeleteFile = await member.call('mutation', 'files.delete', { fileId: keep.id });
      results.deleteUnknownFile = await call('mutation', 'files.delete', { fileId: 99999 });
      results.deleteFileKeep = await call('mutation', 'files.delete', { fileId: keep.id });
      results.deleteFileOnly = await call('mutation', 'files.delete', { fileId: onlyFile.id });
      results.deleteFileAgain = await call('mutation', 'files.delete', { fileId: onlyFile.id });
      results.historyAfter = await call('query', 'messages.get', { channelId: 1, limit: 2 });
      const removed = await fetch(`${base}/public/${encodeURIComponent(keep.name)}`);
      results.removedFileStatus = removed.status;

      const temporary = (await upload(base, token, 'c.txt', bytes('file c'))).body.id;
      results.memberDeleteTemporary = await member.call('mutation', 'files.deleteTemporary', { fileId: temporary });
      results.deleteTemporaryUnknown = await call('mutation', 'files.deleteTemporary', { fileId: 'nope' });
      results.deleteTemporary = await call('mutation', 'files.deleteTemporary', { fileId: temporary });
      results.deleteTemporaryAgain = await call('mutation', 'files.deleteTemporary', { fileId: temporary });
      results.sendDeletedTemporary = await call('mutation', 'messages.send', { channelId: 1, content: '<p>x</p>', files: [temporary] });

      results.closeTextChannel = await call('mutation', 'dms.close', { channelId: 1 });
      results.closeUnknown = await call('mutation', 'dms.close', { channelId: 9999 });
      results.closeDm = await call('mutation', 'dms.close', { channelId: 5 });
      results.closeDmAgain = await call('mutation', 'dms.close', { channelId: 5 });
      results.memberCloseDm = await member.call('mutation', 'dms.close', { channelId: 5 });
      results.reopenDm = await call('mutation', 'dms.open', { userId: 2 });

      await Bun.sleep(150);
      results.ownerEvents = events;
      results.memberEvents = member.events;
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'admin') {
    const join = async (client: Awaited<ReturnType<typeof connect>>) => {
      const handshake = await client.call('query', 'others.handshake');
      return client.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
    };
    const limits = await call('query', 'others.getRateLimits');
    results.updateRateLimits = await call('mutation', 'others.updateRateLimits', limits.result.data.rateLimits);
    results.addInvite = await call('mutation', 'invites.add', { code: 'compare-invite', maxUses: 1 });
    const register = await fetch(`${base}/login`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ identity: 'compare-new-user', password: 'compare-new-password', invite: 'compare-invite' })
    });
    results.register = { status: register.status };
    const extra = await call('mutation', 'invites.add', { code: 'compare-delete', maxUses: 0 });
    results.deleteInvite = await call('mutation', 'invites.delete', { inviteId: extra.result?.data?.id });

    let newcomer = await connect(base, 'compare-new-user', 'compare-new-password');
    const joined = await join(newcomer);
    const newId = joined.result?.data?.ownUserId;
    results.newUserId = newId;
    results.kick = await call('mutation', 'users.kick', { userId: newId, reason: 'compare kick' });
    await Bun.sleep(100);

    newcomer = await connect(base, 'compare-new-user', 'compare-new-password');
    await join(newcomer);
    const sessions = await call('query', 'users.getSessions', { userId: newId });
    const sessionId = sessions.result?.data?.[0]?.id;
    results.disconnectSession = await call('mutation', 'users.disconnectSession', { userId: newId, sessionId });
    await Bun.sleep(100);

    newcomer = await connect(base, 'compare-new-user', 'compare-new-password');
    await join(newcomer);
    results.ban = await call('mutation', 'users.ban', { userId: newId });
    await Bun.sleep(100);
    results.unban = await call('mutation', 'users.unban', { userId: newId });
    // a second account to delete: deleting cascades to the account's activity rows
    await call('mutation', 'invites.add', { code: 'compare-invite-2', maxUses: 1 });
    await fetch(`${base}/login`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ identity: 'compare-gone-user', password: 'compare-new-password', invite: 'compare-invite-2' })
    });
    const gone = await connect(base, 'compare-gone-user', 'compare-new-password');
    const goneJoined = await join(gone);
    results.delete = await call('mutation', 'users.delete', { userId: goneJoined.result?.data?.ownUserId });
    await Bun.sleep(150);
  }

  if (scenario === 'claim') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      results['owner users.onUpdate'] = await subscribe('users.onUpdate');
      results['member users.onUpdate'] = await member.subscribe('users.onUpdate');
      results.updateServer = await call('mutation', 'others.updateServer');
      results.memberUpdateServer = await member.call('mutation', 'others.updateServer');
      results.ownerWrongToken = await call('mutation', 'others.useSecretToken', { token: 'wrong' });
      results.ownerClaim = await call('mutation', 'others.useSecretToken', { token: 'compare-secret' });
      results.memberNumberToken = await member.call('mutation', 'others.useSecretToken', { token: 5 });
      results.memberClaim = await member.call('mutation', 'others.useSecretToken', { token: 'compare-secret' });
      results.memberSettingsAfter = await member.call('query', 'others.getSettings');
      await Bun.sleep(150);
      results.ownerEvents = events;
      results.memberEvents = member.events;
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'emojis') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      for (const topic of ['emojis.onCreate', 'emojis.onUpdate', 'emojis.onDelete', 'messages.onUpdate']) {
        results[`owner ${topic}`] = await subscribe(topic);
        results[`member ${topic}`] = await member.subscribe(topic);
      }

      // a 1×1 PNG
      const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0));
      const uploadOne = async () => (await upload(base, token, 'party.png', png)).body.id;

      results.memberGetAll = await member.call('query', 'emojis.getAll');
      results.memberAdd = await member.call('mutation', 'emojis.add', [{ fileId: 'x', name: 'nope' }]);
      results.addEmpty = await call('mutation', 'emojis.add', []);
      results.addLongName = await call('mutation', 'emojis.add', [{ fileId: 'x', name: 'ok' }, { fileId: 'x', name: 'y'.repeat(33) }]);
      results.addMissingFile = await call('mutation', 'emojis.add', [{ fileId: 'not-a-temporary-file', name: 'missing' }]);
      // separate calls: the reference picks every name in a batch before inserting, so
      // two similar names in one call collide on the unique index there
      results.add = await call('mutation', 'emojis.add', [
        { fileId: await uploadOne(), name: 'Party Time' },
        { fileId: await uploadOne(), name: 'A Very Long Emoji Name To Trim' }
      ]);
      results.addSameName = await call('mutation', 'emojis.add', [{ fileId: await uploadOne(), name: 'party time' }]);
      results.getAll = await call('query', 'emojis.getAll');
      const list = (results.getAll as any).result?.data ?? [];
      const first = list.find((emoji: { name: string }) => emoji.name === 'party_time');
      const second = list.find((emoji: { name: string }) => emoji.name === 'party_time_1');
      if (!first || !second) throw new Error(`emoji setup failed on ${base}: ${JSON.stringify(results.add)} ${JSON.stringify(list.map((e: { name: string }) => e.name))}`);

      results.renameTaken = await call('mutation', 'emojis.update', { emojiId: second.id, name: 'party_time' });
      results.renameMissing = await call('mutation', 'emojis.update', { emojiId: 99999, name: 'gone' });
      results.renameZero = await call('mutation', 'emojis.update', { emojiId: 0, name: 'zero' });
      results.memberRename = await member.call('mutation', 'emojis.update', { emojiId: second.id, name: 'mine' });
      results.rename = await call('mutation', 'emojis.update', { emojiId: second.id, name: 'confetti' });
      results.react = await call('mutation', 'messages.toggleReaction', { messageId: 1, emoji: 'confetti' });
      results.reactedMessage = await call('query', 'messages.getOne', { messageId: 1 });
      results.memberDelete = await member.call('mutation', 'emojis.delete', { emojiId: first.id });
      results.delete = await call('mutation', 'emojis.delete', { emojiId: second.id });
      results.deleteAgain = await call('mutation', 'emojis.delete', { emojiId: second.id });
      results.messageAfterDelete = await call('query', 'messages.getOne', { messageId: 1 });
      results.getAllAfter = await call('query', 'emojis.getAll');

      await Bun.sleep(150);
      results.ownerEvents = events;
      results.memberEvents = member.events;
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'profiles') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      results['owner users.onUpdate'] = await subscribe('users.onUpdate');
      results['member users.onUpdate'] = await member.subscribe('users.onUpdate');

      const profile = (input: object) => call('mutation', 'users.update', { name: 'Profile One', profileColor: '#123456', ...input });
      results.update = await profile({ name: '  Renamed One  ', bio: 'Hello there' });
      results.updateNoBio = await profile({});
      results.badColor = await profile({ profileColor: 'red' });
      results.emptyName = await profile({ name: '   ' });
      results.longName = await profile({ name: 'n'.repeat(25) });
      results.protectedName = await profile({ name: '__deleted_user__' });
      results.longBio = await profile({ bio: 'b'.repeat(161) });

      const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0));
      const avatar = (await upload(base, token, 'me.png', png)).body.id;
      const banner = (await upload(base, token, 'wide.png', png)).body.id;
      const text = (await upload(base, token, 'notes.txt', new TextEncoder().encode('not an image'))).body.id;
      results.avatarText = await call('mutation', 'users.changeAvatar', { fileId: text });
      results.avatarMissing = await call('mutation', 'users.changeAvatar', { fileId: 'not-a-temporary-file' });
      results.avatar = await call('mutation', 'users.changeAvatar', { fileId: avatar });
      results.banner = await call('mutation', 'users.changeBanner', { fileId: banner });
      results.clearAvatar = await call('mutation', 'users.changeAvatar', {});
      results.clearBanner = await call('mutation', 'users.changeBanner', {});

      const passwordInput = (input: object) => call('mutation', 'users.updatePassword', {
        currentPassword: password, newPassword: 'changed-password-1', confirmNewPassword: 'changed-password-1', ...input
      });
      // the member's own bucket: one account gets five password attempts a minute, and a
      // development reference build does not limit at all
      results.wrongPassword = await member.call('mutation', 'users.updatePassword', {
        currentPassword: 'definitely wrong', newPassword: 'changed-password-1', confirmNewPassword: 'changed-password-1'
      });
      results.mismatch = await passwordInput({ confirmNewPassword: 'something else' });
      results.samePassword = await passwordInput({ newPassword: password, confirmNewPassword: password });
      results.shortPassword = await passwordInput({ newPassword: 'abc', confirmNewPassword: 'abc' });

      const closed = new Promise((resolve) => ws.addEventListener('close', (event) => resolve({ code: event.code, reason: event.reason })));
      results.changePassword = await passwordInput({});
      results.closedWith = await Promise.race([closed, Bun.sleep(3000).then(() => 'still open')]);

      const login = async (secret: string) => (await fetch(`${base}/login`, {
        method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ identity, password: secret })
      })).status;
      results.oldPasswordLogin = await login(password);
      results.newPasswordLogin = await login('changed-password-1');

      // back to the test password, so the account keeps working
      const restored = await connect(base, identity, 'changed-password-1');
      const h = await restored.call('query', 'others.handshake');
      await restored.call('query', 'others.joinServer', { handshakeHash: h.result.data.handshakeHash });
      results.restore = await restored.call('mutation', 'users.updatePassword', {
        currentPassword: 'changed-password-1', newPassword: password, confirmNewPassword: password
      });
      await Bun.sleep(150);
      results.ownerEvents = events;
      results.memberEvents = member.events;
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'voice') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      const memberJoin = await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      const memberId = memberJoin.result.data.ownUserId;
      const ownerId = joined.result.data.ownUserId;
      const voiceTopics = ['voice.onJoin', 'voice.onLeave', 'voice.onUpdateState', 'voice.onReaction', 'voice.onMoved', 'voice.onChannelStateUpdate', 'channels.onCreate'];
      for (const topic of voiceTopics) {
        results[`owner ${topic}`] = await subscribe(topic);
        results[`member ${topic}`] = await member.subscribe(topic);
      }

      results.notInVoice = await call('query', 'voice.getProducers');
      results.joinText = await call('mutation', 'voice.join', { channelId: 1, state: { micMuted: false, soundMuted: false } });
      results.joinMissing = await call('mutation', 'voice.join', { channelId: 9999, state: { micMuted: false, soundMuted: false } });
      results.ownerJoin = await call('mutation', 'voice.join', { channelId: 3, state: { micMuted: false, soundMuted: true } });
      const capabilities = (results.ownerJoin as any).result?.data?.routerRtpCapabilities;
      if (!capabilities) throw new Error(`voice join failed on ${base}: ${JSON.stringify(results.ownerJoin)}`);
      results.memberJoin = await member.call('mutation', 'voice.join', { channelId: 3, state: { micMuted: true, soundMuted: false } });

      // producer events reach the room the connection was in when it subscribed
      results['owner voice.onNewProducer'] = await subscribe('voice.onNewProducer');
      results['member voice.onNewProducer'] = await member.subscribe('voice.onNewProducer');
      results['member voice.onProducerClosed'] = await member.subscribe('voice.onProducerClosed');

      results.produceNoTransport = await call('mutation', 'voice.produce', { transportId: 'x', kind: 'audio', rtpParameters: {} });
      results.producerTransport = await call('mutation', 'voice.createProducerTransport');
      const transportId = (results.producerTransport as any).result?.data?.id;
      results.produce = await call('mutation', 'voice.produce', {
        transportId,
        kind: 'audio',
        rtpParameters: {
          mid: '0',
          codecs: [{ mimeType: 'audio/opus', payloadType: 100, clockRate: 48000, channels: 2,
            parameters: { minptime: 10, useinbandfec: 1 }, rtcpFeedback: [{ type: 'transport-cc', parameter: '' }] }],
          headerExtensions: [{ uri: 'urn:ietf:params:rtp-hdrext:sdes:mid', id: 1, encrypt: false, parameters: {} }],
          encodings: [{ ssrc: 11111111, dtx: false }],
          rtcp: { cname: 'compare', reducedSize: true }
        }
      });
      results.memberProducers = await member.call('query', 'voice.getProducers');
      results.consumeNoTransport = await member.call('mutation', 'voice.consume', { kind: 'audio', remoteId: ownerId, rtpCapabilities: capabilities });
      results.consumerTransport = await member.call('mutation', 'voice.createConsumerTransport');
      results.consumeMissing = await member.call('mutation', 'voice.consume', { kind: 'video', remoteId: ownerId, rtpCapabilities: capabilities });
      results.consume = await member.call('mutation', 'voice.consume', { kind: 'audio', remoteId: ownerId, rtpCapabilities: capabilities, paused: true });
      results.pauseMissing = await member.call('mutation', 'voice.setConsumerPaused', { remoteId: ownerId, kind: 'video', paused: true });
      results.qualityNoSimulcast = await member.call('mutation', 'voice.setConsumerQuality', { remoteId: ownerId, kind: 'video', quality: { mode: 'auto' } });
      results.updateState = await call('mutation', 'voice.updateState', { micMuted: true, webcamEnabled: true });
      results.react = await call('mutation', 'voice.sendReaction', { emoji: 'fox' });
      results.reactUnknown = await call('mutation', 'voice.sendReaction', { emoji: 'Not An Emoji!' });

      results.memberMoves = await member.call('mutation', 'voice.moveUser', { userId: ownerId, channelId: 4 });
      results.moveToText = await call('mutation', 'voice.moveUser', { userId: memberId, channelId: 1 });
      results.moveSame = await call('mutation', 'voice.moveUser', { userId: memberId, channelId: 3 });
      results.move = await call('mutation', 'voice.moveUser', { userId: memberId, channelId: 4 });
      results.memberJoinsMoved = await member.call('mutation', 'voice.join', { channelId: 4, state: { micMuted: false, soundMuted: false } });

      // a camera whose sender loses ENABLE_WEBCAM stops (stopRevokedVoiceStreams)
      results['owner voice.onProducerClosed'] = await subscribe('voice.onProducerClosed');
      results.memberProducerTransport = await member.call('mutation', 'voice.createProducerTransport');
      results.memberCamera = await member.call('mutation', 'voice.produce', {
        transportId: (results.memberProducerTransport as any).result?.data?.id,
        kind: 'video',
        rtpParameters: {
          mid: '1',
          codecs: [{ mimeType: 'video/VP8', payloadType: 101, clockRate: 90000, parameters: {},
            rtcpFeedback: [{ type: 'nack', parameter: '' }, { type: 'transport-cc', parameter: '' }] }],
          headerExtensions: [{ uri: 'urn:ietf:params:rtp-hdrext:sdes:mid', id: 1, encrypt: false, parameters: {} }],
          encodings: [{ ssrc: 22222222 }],
          rtcp: { cname: 'compare-video', reducedSize: true }
        }
      });
      results.memberCameraOn = await member.call('mutation', 'voice.updateState', { webcamEnabled: true });
      results['member room 4 voice.onProducerClosed'] = await member.subscribe('voice.onProducerClosed');
      const memberPermissions = ['JOIN_VOICE_CHANNELS', 'SEND_MESSAGES', 'UPLOAD_FILES', 'SET_PROFILE_IMAGE', 'SHARE_SCREEN', 'ENABLE_WEBCAM', 'SEND_VOICE_REACTION'];
      const memberRole = (input: object) => call('mutation', 'roles.update', {
        roleId: 2, name: 'Member', color: '#FFFFFF', permissions: memberPermissions,
        storageQuotaOverrideEnabled: false, storageSpaceQuota: 0, ...input
      });
      results.revokeWebcam = await memberRole({ permissions: memberPermissions.filter((p) => p !== 'ENABLE_WEBCAM') });
      await Bun.sleep(150);
      results.cameraAfterRevoke = await call('query', 'voice.getProducers');
      results.restoreWebcam = await memberRole({});
      const closedVideo = (member.events['voice.onProducerClosed'] ?? []).some((event: any) => event.kind === 'video');
      const cameraOff = (member.events['voice.onUpdateState'] ?? []).some(
        (event: any) => event.userId === memberId && event.state?.webcamEnabled === false
      );
      if (!closedVideo || !cameraOff) {
        throw new Error(`expected the revoked camera to stop on ${base}: closed ${closedVideo}, camera off ${cameraOff}`);
      }

      results.closeProducer = await call('mutation', 'voice.closeProducer', { kind: 'audio' });
      results.closeAgain = await call('mutation', 'voice.closeProducer', { kind: 'audio' });
      results.ownerLeave = await call('mutation', 'voice.leave');
      results.ownerLeaveAgain = await call('mutation', 'voice.leave');
      results.memberLeave = await member.call('mutation', 'voice.leave');
      await Bun.sleep(200);
      results.ownerEvents = events;
      results.memberEvents = member.events;
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'roles') {
    const member = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
    try {
      const handshake = await member.call('query', 'others.handshake');
      const memberJoin = await member.call('query', 'others.joinServer', { handshakeHash: handshake.result.data.handshakeHash });
      const memberId = memberJoin.result.data.ownUserId;
      const ownerId = joined.result.data.ownUserId;
      const topics = ['roles.onCreate', 'roles.onUpdate', 'roles.onDelete', 'users.onUpdate', 'channels.onCreate', 'channels.onDelete', 'channels.onPermissionsUpdate', 'plugins.onCapabilityAccessChange'];
      for (const topic of topics) {
        results[`owner ${topic}`] = await subscribe(topic);
        results[`member ${topic}`] = await member.subscribe(topic);
      }

      results.memberGetAll = await member.call('query', 'roles.getAll');
      results.memberAdd = await member.call('mutation', 'roles.add');
      results.getAll = await call('query', 'roles.getAll');
      results.add = await call('mutation', 'roles.add');
      const roleId = (results.add as any).result?.data;
      if (typeof roleId !== 'number') throw new Error('roles comparison requires an owner test account');

      const update = (input: object) => call('mutation', 'roles.update', {
        roleId, name: 'Readers', color: '#3366ff', permissions: ['SEND_MESSAGES'],
        storageQuotaOverrideEnabled: false, storageSpaceQuota: 0, ...input
      });
      results.badColor = await update({ color: 'blue' });
      results.longName = await update({ name: 'x'.repeat(27) });
      results.badPermission = await update({ permissions: ['FLY'] });
      results.missingRole = await update({ roleId: 9999 });
      results.update = await update({ permissions: ['SEND_MESSAGES', 'MANAGE_CHANNELS'], storageQuotaOverrideEnabled: true, storageSpaceQuota: 1048576 });
      results.memberUpdate = await member.call('mutation', 'roles.update', {
        roleId, name: 'x', color: '#ffffff', permissions: [], storageQuotaOverrideEnabled: false, storageSpaceQuota: 0
      });

      const channel = await call('mutation', 'channels.add', { categoryId: 1, type: 'TEXT', name: 'Role gated' });
      const channelId = channel.result.data;
      await call('mutation', 'channels.update', { channelId, private: true });
      await call('mutation', 'channels.updatePermissions', { channelId, roleId, permissions: ['VIEW_CHANNEL', 'SEND_MESSAGES'] });
      results.hiddenBefore = await member.call('query', 'messages.get', { channelId });

      results.memberAssigns = await member.call('mutation', 'users.addRole', { userId: memberId, roleId });
      results.assignMissingUser = await call('mutation', 'users.addRole', { userId: 99999, roleId });
      results.assignMissingRole = await call('mutation', 'users.addRole', { userId: memberId, roleId: 99999 });
      results.assign = await call('mutation', 'users.addRole', { userId: memberId, roleId });
      results.assignAgain = await call('mutation', 'users.addRole', { userId: memberId, roleId });
      results.visibleAfterAssign = await member.call('query', 'messages.get', { channelId });
      results.memberActsOnOwner = await member.call('mutation', 'users.removeRole', { userId: ownerId, roleId: 1 });
      results.unassign = await call('mutation', 'users.removeRole', { userId: memberId, roleId });
      results.unassignAgain = await call('mutation', 'users.removeRole', { userId: memberId, roleId });
      results.hiddenAfterRemove = await member.call('query', 'messages.get', { channelId });

      results.setDefault = await call('mutation', 'roles.setDefault', { roleId });
      results.setDefaultSame = await call('mutation', 'roles.setDefault', { roleId });
      results.deleteDefault = await call('mutation', 'roles.delete', { roleId });
      results.setDefaultBack = await call('mutation', 'roles.setDefault', { roleId: 2 });
      results.deletePersistent = await call('mutation', 'roles.delete', { roleId: 1 });
      await call('mutation', 'users.addRole', { userId: memberId, roleId });
      results.delete = await call('mutation', 'roles.delete', { roleId });
      results.deleteMissing = await call('mutation', 'roles.delete', { roleId });
      results.memberAfterDelete = await member.call('query', 'messages.get', { channelId });
      results.getAllAfter = await call('query', 'roles.getAll');
      results.memberJoinAfter = (await (async () => {
        const again = await connect(base, env.ACCORDANCE_TEST_IDENTITY_2, env.ACCORDANCE_TEST_PASSWORD_2);
        const h = await again.call('query', 'others.handshake');
        const j = await again.call('query', 'others.joinServer', { handshakeHash: h.result.data.handshakeHash });
        again.ws.close();
        return j.result?.data?.users?.find((user: { id: number }) => user.id === memberId);
      })());

      await Bun.sleep(150);
      results.ownerEvents = events;
      results.memberEvents = member.events;
      if ((results.visibleAfterAssign as any).error || !(results.hiddenAfterRemove as any).error ||
          !member.events['channels.onCreate']?.length || !member.events['channels.onDelete']?.length) {
        throw new Error('expected role assignment to grant and revoke private-channel access');
      }
    } finally {
      member.ws.close();
    }
  }

  if (scenario === 'search') {
    const own = joined.result.data.ownUserId;
    const other = joined.result.data.users.find(
      (user: { id: number }) => user.id !== own && user.id !== 1
    );
    if (!other) throw new Error('search comparison requires a second test account');

    const dm = await call('mutation', 'dms.open', { userId: other.id });
    await call('mutation', 'messages.send', {
      channelId: dm.result.data.channelId,
      content: '<p>SearchNeedle private DM</p>'
    });
    const file = await upload(base, token, 'SearchNeedle [??].txt', new TextEncoder().encode('search comparison fixture'));
    const sent = await call('mutation', 'messages.send', {
      channelId: 1,
      content: '<p>SearchNeedle [??] <strong>Ångström</strong></p>',
      files: [file.body.id]
    });
    const messageId = sent.result.data;

    for (const query of ['  sEaRcHnEeDlE  ', '[??]', 'ångström', 'overflowfixture', 'fixture-not-found', ' x ', 'a'.repeat(25)]) {
      results[query] = await call('query', 'messages.search', { query });
    }
    const matches = (results['  sEaRcHnEeDlE  '] as any).result?.data;
    if (matches?.messages.length !== 1 || matches.messages[0].id !== messageId ||
        matches?.files.length !== 1 || matches.files[0].messageId !== messageId) {
      throw new Error('expected one public message and its attachment, with DMs excluded');
    }
    if (joined.result.data.publicSettings.storageSignedUrlsEnabled &&
        !(matches.files[0].file._accessToken && matches.messages[0].files[0]._accessToken)) {
      throw new Error('expected signed tokens on both file results');
    }
  }

  if (scenario === 'chat') {
    const own = joined.result.data.ownUserId;
    const other = joined.result.data.users.find(
      (user: { id: number }) => user.id !== own && user.id !== 1
    );

    results.historyBefore = await call('query', 'messages.get', { channelId: 1, limit: 5 });
    results.emptyMessage = await call('mutation', 'messages.send', { channelId: 1, content: '<p> </p>' });
    results.scriptOnly = await call('mutation', 'messages.send', { channelId: 1, content: '<script>x</script>' });
    results.unknownChannel = await call('query', 'messages.get', { channelId: 9999 });

    const file = await upload(base, token, 'notes ü.txt', new TextEncoder().encode('hello from compare'));
    results.upload = file;

    results.send = await call('mutation', 'messages.send', {
      channelId: 1,
      content: '<p>Hello <strong>world</strong><script>bad()</script> <a href="https://example.com" target="_blank">link</a></p>',
      files: [file.body.id]
    });
    results.historyAfter = await call('query', 'messages.get', { channelId: 1, limit: 2 });

    const stored = results.historyAfter as any;
    const attachment = stored.result?.data?.messages?.[0]?.files?.[0];

    if (attachment) {
      const response = await fetch(`${base}/public/${encodeURIComponent(attachment.name)}`);
      results.publicFile = {
        status: response.status,
        type: response.headers.get('content-type'),
        disposition: response.headers.get('content-disposition'),
        etag: response.headers.get('etag'),
        cache: response.headers.get('cache-control'),
        body: await response.text()
      };
    }

    results.openDm = other ? await call('mutation', 'dms.open', { userId: other.id }) : 'no other user';
    results.openDmAgain = other ? await call('mutation', 'dms.open', { userId: other.id }) : 'no other user';
    results.dmWithSelf = await call('mutation', 'dms.open', { userId: own });
    results.unknownProcedure = await call('query', 'nothing.here');
  }

  if (scenario === 'threads') {
    const own = joined.result.data.ownUserId;
    const other = joined.result.data.users.find(
      (user: { id: number }) => user.id !== own && user.id !== 1
    );
    const topics = [
      'messages.onNew',
      'messages.onUpdate',
      'messages.onDelete',
      'messages.onTyping',
      'messages.onThreadReplyCountUpdate',
      'threads.onFollowUpdate',
      'channels.onReadStateUpdate',
      'channels.onReadStateDelta'
    ];

    for (const topic of topics) results[`subscribe ${topic}`] = await subscribe(topic);

    const root = await call('mutation', 'messages.send', { channelId: 2, content: '<p>thread root</p>' });
    const rootId = root.result?.data;
    results.root = root;
    results.reply = await call('mutation', 'messages.send', {
      channelId: 2,
      parentMessageId: rootId,
      content: `<p>hi <span data-type="mention" data-user-id="${other?.id}" class="mention">@x</span></p>`
    });
    results.replyToReply = await call('mutation', 'messages.send', {
      channelId: 2,
      parentMessageId: results.reply && (results.reply as any).result?.data,
      content: '<p>nested</p>'
    });
    results.wrongChannelParent = await call('mutation', 'messages.send', {
      channelId: 1,
      parentMessageId: rootId,
      content: '<p>x</p>'
    });
    const replyId = (results.reply as any).result?.data;

    results.thread = await call('query', 'messages.getThread', { parentMessageId: rootId });
    results.threadOfReply = await call('query', 'messages.getThread', { parentMessageId: replyId });
    results.followed = await call('query', 'threads.getFollowed', {});
    results.unfollow = await call('mutation', 'threads.setFollow', { parentMessageId: rootId, follow: false });
    results.follow = await call('mutation', 'threads.setFollow', { parentMessageId: rootId, follow: true });
    results.markThread = await call('mutation', 'threads.markAsRead', { parentMessageId: rootId });
    results.edit = await call('mutation', 'messages.edit', { messageId: replyId, content: '<p>edited <em>reply</em></p>' });
    results.editEmpty = await call('mutation', 'messages.edit', { messageId: replyId, content: '<p></p>' });
    results.react = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: 'fox' });
    results.reactCharacter = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: '🦊' });
    results.reactUnknown = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: 'Not An Emoji!' });
    results.unreact = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: 'fox' });
    results.pin = await call('mutation', 'messages.togglePin', { messageId: rootId });
    results.pinReply = await call('mutation', 'messages.togglePin', { messageId: replyId });
    results.pinned = await call('query', 'messages.getPinned', { channelId: 2 });
    results.getOne = await call('query', 'messages.getOne', { messageId: rootId });
    results.getMissing = await call('query', 'messages.getOne', { messageId: 99999 });
    results.typing = await call('mutation', 'messages.signalTyping', { channelId: 2, parentMessageId: rootId });
    results.markChannel = await call('mutation', 'channels.markAsRead', { channelId: 2 });
    results.deleteReply = await call('mutation', 'messages.delete', { messageId: replyId });
    results.threadAfter = await call('query', 'messages.getThread', { parentMessageId: rootId });
    results.history = await call('query', 'messages.get', { channelId: 2, limit: 3 });

    await new Promise((resolve) => setTimeout(resolve, 500));
    results.events = events;
  }

  ws.close();
  return results;
};

const VOLATILE = new Set([
  'handshakeHash',
  'serverVersion',
  'token',
  '_accessToken',
  '_accessTokenExpiresAt',
  'status',
  'path',
  // tRPC adds error stacks outside production; the reference runs as a dev server here
  'stack'
]);

// rows written during the run carry the time they were written
const RUN_STARTED = Date.now() - 1000;

const normalize = (value: unknown, key = ''): unknown => {
  if (Array.isArray(value)) return value.map((item) => normalize(item));
  if (value && typeof value === 'object') {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([inner]) => !VOLATILE.has(inner))
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([inner, item]) => [inner, normalize(item, inner)])
    );
  }
  if (typeof value === 'number' && value >= RUN_STARTED && value < RUN_STARTED + 3_600_000) {
    return '<time of this run>';
  }
  if (scenario === 'settings' && (key === 'usedSpace' || key === 'freeSpace') && typeof value === 'number' && value > 1e9) {
    return '<disk usage>';
  }
  if (scenario === 'files' && key === 'expiresAt' && typeof value === 'number' && value > RUN_STARTED) {
    return '<signed link expiry>';
  }
  if (key === 'id' && typeof value === 'string' && /^[0-9a-f-]{36}$/.test(value)) {
    return '<temporary id>';
  }
  if (scenario === 'voice') {
    if (typeof value === 'string' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(value)) {
      return '<media id>';
    }
    if (MEDIA_VOLATILE.has(key)) return '<per transport>';
  }
  return value;
};

// fresh per transport, consumer or listener: ICE credentials, DTLS fingerprints, SSRCs,
// candidate addresses and ports (each server listens on its own WebRTC port)
const MEDIA_VOLATILE = new Set(['usernameFragment', 'password', 'value', 'ssrc', 'cname', 'port', 'address', 'ip', 'foundation', 'priority']);

const differences: string[] = [];

const diff = (a: unknown, b: unknown, path: string) => {
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) differences.push(`${path}: length ${a.length} vs ${b.length}`);
    for (let i = 0; i < Math.min(a.length, b.length); i++) diff(a[i], b[i], `${path}[${i}]`);
    return;
  }
  if (a && b && typeof a === 'object' && typeof b === 'object') {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
    for (const key of keys) {
      if (!(key in a)) differences.push(`${path}.${key}: only in rust`);
      else if (!(key in b)) differences.push(`${path}.${key}: only in reference`);
      else diff((a as never)[key], (b as never)[key], `${path}.${key}`);
    }
    return;
  }
  if (JSON.stringify(a) !== JSON.stringify(b)) {
    differences.push(`${path}: ${JSON.stringify(a)} vs ${JSON.stringify(b)}`);
  }
};

const [reference, rust] = await Promise.all([run(referenceUrl), run(rustUrl)]);

diff(normalize(reference), normalize(rust), '');

if (differences.length === 0) {
  console.log(`identical after normalizing (${scenario}):`, Object.keys(reference).join(', '));
} else {
  console.log(`${differences.length} difference(s) (reference vs rust):`);
  for (const line of differences.slice(0, 80)) console.log(' ', line);
  process.exitCode = 1;
}
