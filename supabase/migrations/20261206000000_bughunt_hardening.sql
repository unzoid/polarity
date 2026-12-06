-- Hardening migration:
--   1. Playlists primary key scoped per profile: (profile_id, id) instead of global (id),
--      preventing cross-account RLS collisions on shared devices and cross-profile hijacking.
--   2. Friends multiplexed presence:
--      - Strip 'watching'/'party' in `friend_settings_presence_cleanup` when `show_watching`
--        or `joinable` are turned off, and fan out the sanitized presence.
--      - Enforce `show_watching`/`joinable` stripping on read in `friend_list_presence`.
--      - Cap `friend_presence.presence` row size at 2048 bytes, whitelist keys
--        (`id`, `seq`, `watching`, `party`) and rate-limit `friend_set_presence`
--        (30 updates per minute per account via `friend_tries`).
--   3. Per-profile row caps & playlist live limit on UPDATE:
--      - Reject cross-profile `profile_id` reassignment on `library`, `progress`,
--        `anime_links` and `playlists`.
--      - Enforce the 100-live-playlist cap on UPDATE / upsert conflict revivals
--        (`deleted` transitioning from true to false).
--   4. Account-level library cap (10,000 rows): purge >90-day tombstones across all of the
--      account's profiles and re-count before raising `library_limit`.
--   5. TV sign-in:
--      - Serialize `tv_sign_in_try` per user with a transaction-scoped advisory lock.
--      - Add a two-phase claim lease (`claiming_until`, `tv_sign_in_claim_begin`,
--        `tv_sign_in_claim_finish`, `tv_sign_in_claim_release`) so transient auth errors
--        during token minting do not destroy an approval before the TV can retry.

-- --- 1. Playlists primary key: (profile_id, id) ------------------------------

alter table public.playlists
  drop constraint playlists_pkey,
  add primary key (profile_id, id);

-- --- 2. Friends presence privacy, size cap, key whitelist & rate limit -------

-- Clean any existing rows that violate privacy flags or the new 2048-byte cap.
delete from public.friend_presence fp
  where pg_column_size(fp.presence) > 2048
     or not exists (
       select 1 from public.friend_settings s
       where s.profile_id = fp.profile_id and s.show_online
     );

update public.friend_presence fp
  set presence = case
    when not s.show_watching and not s.joinable then fp.presence - 'watching' - 'party'
    when not s.show_watching then fp.presence - 'watching'
    when not s.joinable then fp.presence - 'party'
    else fp.presence
  end
  from public.friend_settings s
  where s.profile_id = fp.profile_id
    and ((not s.show_watching and fp.presence ? 'watching')
      or (not s.joinable and fp.presence ? 'party'));

alter table public.friend_presence
  add constraint friend_presence_size check (pg_column_size(presence) <= 2048);

alter table public.friend_tries
  drop constraint friend_tries_kind_check,
  add constraint friend_tries_kind_check check (kind in ('code', 'invite', 'presence'));

create or replace function public.friend_set_presence(p uuid, state jsonb) returns void
language plpgsql security definer set search_path = '' as $$
declare
  cfg public.friend_settings;
  sanitized jsonb;
begin
  perform public.friend_own(p);
  select * into cfg from public.friend_settings where profile_id = p;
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

create or replace function public.friend_list_presence(p uuid)
returns table (id uuid, presence jsonb)
language plpgsql stable security definer set search_path = '' as $$
begin
  perform public.friend_own(p);
  return query
    select
      fp.profile_id,
      case
        when not s.show_watching and not s.joinable then fp.presence - 'watching' - 'party'
        when not s.show_watching then fp.presence - 'watching'
        when not s.joinable then fp.presence - 'party'
        else fp.presence
      end
    from public.friendships f
    join public.friend_presence fp on fp.profile_id = case when f.a = p then f.b else f.a end
    join public.friend_settings s on s.profile_id = fp.profile_id and s.show_online
    where (f.a = p or f.b = p)
      and f.state = 'accepted'
      and fp.updated_at > now() - interval '5 minutes';
end $$;

create or replace function public.friend_settings_clear_presence() returns trigger
language plpgsql security definer set search_path = '' as $$
declare
  current_presence jsonb;
  sanitized jsonb;
begin
  if tg_op = 'DELETE' or not new.show_online then
    delete from public.friend_presence where profile_id = old.profile_id;
    perform public.friend_presence_fanout(old.profile_id, null);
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

drop trigger if exists friend_settings_presence_cleanup on public.friend_settings;
create trigger friend_settings_presence_cleanup
  after update of show_online, show_watching, joinable or delete on public.friend_settings
  for each row execute function public.friend_settings_clear_presence();

-- --- 3 & 4. Immutable profile_id, playlist revival cap & account tombstone purge ---

create function public.forbid_profile_reassignment() returns trigger
language plpgsql security invoker set search_path = '' as $$
begin
  if new.profile_id is distinct from old.profile_id then
    raise exception 'immutable_profile_id'
      using hint = format('Rows in %s cannot change profile_id.', tg_table_name);
  end if;
  return new;
end $$;

create trigger library_immutable_profile before update on public.library
  for each row execute function public.forbid_profile_reassignment();
create trigger progress_immutable_profile before update on public.progress
  for each row execute function public.forbid_profile_reassignment();
create trigger anime_links_immutable_profile before update on public.anime_links
  for each row execute function public.forbid_profile_reassignment();
create trigger playlists_immutable_profile before update on public.playlists
  for each row execute function public.forbid_profile_reassignment();

create function public.enforce_playlist_update_limit() returns trigger
language plpgsql security invoker set search_path = '' as $$
declare
  p record;
begin
  for p in select distinct t.profile_id, pr.user_id
    from next_rows t
    join prev_rows o on o.profile_id = t.profile_id and o.id = t.id
    join public.profiles pr on pr.id = t.profile_id
    where o.deleted and not t.deleted
    order by pr.user_id, t.profile_id
  loop
    perform pg_advisory_xact_lock(hashtextextended('playlists:' || p.user_id::text, 0));
    if (select count(*) from public.playlists where profile_id = p.profile_id and not deleted) > 100 then
      raise exception 'playlist_limit' using hint = 'A profile can have up to 100 playlists.';
    end if;
  end loop;
  return null;
end $$;

create trigger playlists_live_cap_on_update after update on public.playlists
  referencing old table as prev_rows new table as next_rows
  for each statement execute function public.enforce_playlist_update_limit();

create or replace function public.enforce_row_caps() returns trigger
language plpgsql security invoker set search_path = '' as $$
declare
  per_profile int := tg_argv[0]::int;
  per_account int := tg_argv[1]::int;
  code text := tg_argv[2];
  p record;
  n bigint;
begin
  for p in select distinct t.profile_id, pr.user_id
    from added t join public.profiles pr on pr.id = t.profile_id
    order by pr.user_id, t.profile_id
  loop
    perform pg_advisory_xact_lock(hashtextextended(tg_table_name || ':' || p.user_id::text, 0));
    if tg_table_name = 'playlists' then
      if (select count(*) from public.playlists where profile_id = p.profile_id and not deleted) > 100 then
        raise exception 'playlist_limit' using hint = 'A profile can have up to 100 playlists.';
      end if;
    end if;
    execute format('select count(*) from public.%I where profile_id = $1', tg_table_name) into n using p.profile_id;
    if n > per_profile then
      if tg_table_name = 'library' then
        delete from public.library
          where profile_id = p.profile_id and kind >= 128 and synced_at < now() - interval '90 days';
      elsif tg_table_name = 'playlists' then
        delete from public.playlists
          where profile_id = p.profile_id and deleted and synced_at < now() - interval '90 days';
      end if;
      execute format('select count(*) from public.%I where profile_id = $1', tg_table_name) into n using p.profile_id;
    end if;
    if n > per_profile then
      raise exception '%', code
        using hint = format('A profile can keep up to %s rows in %s.', per_profile, tg_table_name);
    end if;
    if per_account > 0 then
      execute format('select count(*) from public.%I t join public.profiles pr on pr.id = t.profile_id where pr.user_id = $1',
        tg_table_name) into n using p.user_id;
      if n > per_account and tg_table_name = 'library' then
        delete from public.library l
          using public.profiles pr
          where l.profile_id = pr.id
            and pr.user_id = p.user_id
            and l.kind >= 128
            and l.synced_at < now() - interval '90 days';
        execute format('select count(*) from public.%I t join public.profiles pr on pr.id = t.profile_id where pr.user_id = $1',
          tg_table_name) into n using p.user_id;
      end if;
      if n > per_account then
        raise exception '%', code
          using hint = format('An account can keep up to %s rows in %s.', per_account, tg_table_name);
      end if;
    end if;
  end loop;
  return null;
end $$;

-- --- 5. TV sign-in advisory lock & two-phase claim lease ---------------------

create or replace function public.tv_sign_in_try(p_user uuid)
returns void language plpgsql security invoker set search_path = '' as $$
begin
  perform pg_advisory_xact_lock(hashtextextended('tv_sign_in_tries:' || p_user::text, 0));
  delete from public.tv_sign_in_tries where at <= now() - interval '10 minutes';
  if (select count(*) from public.tv_sign_in_tries where user_id = p_user) >= 10 then
    raise exception 'rate_limited';
  end if;
  insert into public.tv_sign_in_tries (user_id) values (p_user);
end $$;

alter table public.tv_sign_in
  add column claiming_until timestamptz;

create function public.tv_sign_in_claim_begin(p_poll_hash text)
returns table (state text, user_id uuid) language plpgsql security invoker set search_path = '' as $$
declare
  r public.tv_sign_in;
begin
  select * into r from public.tv_sign_in t where t.poll_hash = p_poll_hash for update;
  if not found or r.expires_at <= now() then
    delete from public.tv_sign_in t where t.poll_hash = p_poll_hash;
    return query select 'expired'::text, null::uuid;
  elsif r.answer is null then
    return query select 'pending'::text, null::uuid;
  elsif r.answer = 'denied' then
    delete from public.tv_sign_in t where t.id = r.id;
    return query select 'denied'::text, null::uuid;
  elsif r.claiming_until is not null and r.claiming_until > now() then
    return query select 'pending'::text, null::uuid;
  else
    update public.tv_sign_in t
      set claiming_until = now() + interval '30 seconds'
      where t.id = r.id;
    return query select r.answer, r.user_id;
  end if;
end $$;

create function public.tv_sign_in_claim_finish(p_poll_hash text)
returns void language plpgsql security invoker set search_path = '' as $$
begin
  delete from public.tv_sign_in t where t.poll_hash = p_poll_hash;
end $$;

create function public.tv_sign_in_claim_release(p_poll_hash text)
returns void language plpgsql security invoker set search_path = '' as $$
begin
  update public.tv_sign_in t
    set claiming_until = null
    where t.poll_hash = p_poll_hash and t.answer = 'approved';
end $$;

-- --- Grants ------------------------------------------------------------------

revoke all on function public.forbid_profile_reassignment() from public, anon, authenticated;
revoke all on function public.enforce_playlist_update_limit() from public, anon, authenticated;
revoke all on function public.tv_sign_in_claim_begin(text) from public, anon, authenticated;
revoke all on function public.tv_sign_in_claim_finish(text) from public, anon, authenticated;
revoke all on function public.tv_sign_in_claim_release(text) from public, anon, authenticated;
grant execute on function public.tv_sign_in_claim_begin(text) to service_role;
grant execute on function public.tv_sign_in_claim_finish(text) to service_role;
grant execute on function public.tv_sign_in_claim_release(text) to service_role;
