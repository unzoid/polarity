-- Bug-hunt fixes:
--   1. TV sign-in: enforce the per-user 10-tries cap under the per-user advisory
--      lock before querying or updating `tv_sign_in` in both `tv_sign_in_look`
--      and `tv_sign_in_answer`, recording a try row only on misses.
--   2. Friends presence:
--      - Gate offline fanout in `friend_settings_clear_presence` on `found` and
--        `old.show_online`.
--      - Skip no-op updates in `friend_privacy` (taking `FOR UPDATE` first).
--      - Lock `friend_settings` with `FOR SHARE` in `friend_set_presence` so
--        concurrent `friend_privacy`/`friend_off` updates serialize cleanly.

-- --- 1. TV sign-in rate-limit enforcement ------------------------------------

create or replace function public.tv_sign_in_check_tries(p_user uuid)
returns void language plpgsql security invoker set search_path = '' as $$
begin
  perform pg_advisory_xact_lock(hashtextextended('tv_sign_in_tries:' || p_user::text, 0));
  delete from public.tv_sign_in_tries where at <= now() - interval '10 minutes';
  if (select count(*) from public.tv_sign_in_tries where user_id = p_user) >= 10 then
    raise exception 'rate_limited';
  end if;
end $$;

create or replace function public.tv_sign_in_try(p_user uuid)
returns void language plpgsql security invoker set search_path = '' as $$
begin
  perform public.tv_sign_in_check_tries(p_user);
  insert into public.tv_sign_in_tries (user_id) values (p_user);
end $$;

create or replace function public.tv_sign_in_look(p_user uuid, p_code_hash text)
returns text language plpgsql security invoker set search_path = '' as $$
declare
  dev text;
begin
  perform public.tv_sign_in_check_tries(p_user);
  select device into dev from public.tv_sign_in
    where code_hash = p_code_hash and expires_at > now() and answer is null;
  if not found then
    insert into public.tv_sign_in_tries (user_id) values (p_user);
    return null;
  end if;
  return dev;
end $$;

create or replace function public.tv_sign_in_answer(p_user uuid, p_code_hash text, p_approve boolean)
returns boolean language plpgsql security invoker set search_path = '' as $$
begin
  perform public.tv_sign_in_check_tries(p_user);
  update public.tv_sign_in
    set answer = case when p_approve then 'approved' else 'denied' end,
        user_id = case when p_approve then p_user end
    where code_hash = p_code_hash and expires_at > now() and answer is null;
  if found then
    return true;
  end if;
  insert into public.tv_sign_in_tries (user_id) values (p_user);
  return false;
end $$;

revoke all on function public.tv_sign_in_check_tries(uuid) from public, anon, authenticated;
grant execute on function public.tv_sign_in_check_tries(uuid) to service_role;

-- --- 2. Friends presence locking & fanout gating -----------------------------

create or replace function public.friend_privacy(p uuid, show_online boolean, show_watching boolean, joinable boolean) returns void
language plpgsql security definer set search_path = '' as $$
declare
  cur public.friend_settings;
begin
  perform public.friend_own(p);
  select * into cur from public.friend_settings f where f.profile_id = p for update;
  if not found then
    raise exception 'friends_off';
  end if;
  if cur.show_online is not distinct from friend_privacy.show_online
     and cur.show_watching is not distinct from friend_privacy.show_watching
     and cur.joinable is not distinct from friend_privacy.joinable then
    return;
  end if;
  update public.friend_settings f
    set show_online = friend_privacy.show_online,
        show_watching = friend_privacy.show_watching,
        joinable = friend_privacy.joinable
    where f.profile_id = p;
end $$;

create or replace function public.friend_set_presence(p uuid, state jsonb) returns void
language plpgsql security definer set search_path = '' as $$
declare
  cfg public.friend_settings;
  sanitized jsonb;
begin
  perform public.friend_own(p);
  select * into cfg from public.friend_settings where profile_id = p for share;
  if cfg.profile_id is null or not cfg.show_online or state is null then
    delete from public.friend_presence where profile_id = p;
    if found then
      perform public.friend_presence_fanout(p, null);
    end if;
    return;
  end if;
  if jsonb_typeof(state) <> 'object' then
    raise exception 'bad_presence';
  end if;
  sanitized := jsonb_build_object('id', p::text);
  if state ? 'seq' then
    sanitized := sanitized || jsonb_build_object('seq', state -> 'seq');
  end if;
  if cfg.show_watching and state ? 'watching' and state -> 'watching' <> 'null'::jsonb then
    sanitized := sanitized || jsonb_build_object('watching', state -> 'watching');
  end if;
  if cfg.joinable and state ? 'party' and state -> 'party' <> 'null'::jsonb then
    sanitized := sanitized || jsonb_build_object('party', state -> 'party');
  end if;
  if pg_column_size(sanitized) > 2048 then
    raise exception 'presence_too_large';
  end if;
  if public.friend_tries_within('presence', interval '1 minute') >= 30 then
    raise exception 'friend_presence_limit' using hint = 'Up to 30 presence updates can be sent in a minute.';
  end if;
  insert into public.friend_tries(user_id, kind) values (auth.uid(), 'presence');
  insert into public.friend_presence(profile_id, presence, updated_at)
    values (p, sanitized, now())
    on conflict (profile_id) do update
      set presence = excluded.presence, updated_at = excluded.updated_at;
  perform public.friend_presence_fanout(p, sanitized);
end $$;

create or replace function public.friend_settings_clear_presence() returns trigger
language plpgsql security definer set search_path = '' as $$
declare
  current_presence jsonb;
  sanitized jsonb;
begin
  if tg_op = 'DELETE' or not new.show_online then
    delete from public.friend_presence where profile_id = old.profile_id;
    if found and old.show_online then
      perform public.friend_presence_fanout(old.profile_id, null);
    end if;
  elsif not new.show_watching or not new.joinable then
    select presence into current_presence
      from public.friend_presence
      where profile_id = new.profile_id
      for update;
    if found then
      sanitized := current_presence;
      if not new.show_watching then
        sanitized := sanitized - 'watching';
      end if;
      if not new.joinable then
        sanitized := sanitized - 'party';
      end if;
      if sanitized is distinct from current_presence then
        update public.friend_presence
          set presence = sanitized
          where profile_id = new.profile_id;
        perform public.friend_presence_fanout(new.profile_id, sanitized);
      end if;
    end if;
  end if;
  return coalesce(new, old);
end $$;
