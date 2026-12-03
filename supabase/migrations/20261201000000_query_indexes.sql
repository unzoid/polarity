-- Query indexes and trigger/RPC optimizations traced from all PostgREST,
-- Edge Function, Realtime RLS, trigger and foreign-key cascade queries:
--
--   1. Sync pulls (library, progress, anime_links, playlists): composite
--      indexes on (profile_id, synced_at, <tiebreak key>) eliminate full
--      per-profile scans on incremental pulls and remove Sort nodes on
--      paginated pulls (src/lib/account/supabase.ts `pullAll`).
--   2. Profiles covering index: (user_id, id) turns the RLS SubPlan
--      (`select id from profiles where user_id = auth.uid()`),
--      `enforce_row_caps` and `friend_topic_allowed` into an Index Only Scan
--      with zero heap fetches across every per-profile table.
--   3. Foreign-key cascade partial indexes: friendships(blocked_by) and
--      tv_sign_in(user_id) eliminate full sequential scans on profile and
--      account deletion (`profiles.remove`, `delete_own_account`).
--   4. TV sign-in eviction partial index: tv_sign_in(id) where answer is null
--      eliminates scanning thousands of answered rows under the global
--      advisory lock when evicting the oldest unanswered requests.
--   5. Playlists N+1 trigger fix: replaces the per-row `playlists_limit`
--      trigger (which ran a `count(*)` for every row in a batch upsert) with
--      a single per-statement check inside `enforce_row_caps()` backed by a
--      partial index on live playlists (`where not deleted`).
--   6. Friends RPC optimizations:
--      - `friend_caps`: consolidates 3 separate friendship scans into 1.
--      - `friend_pair`, `friend_remove`, `friend_block`, `friend_unblock`:
--        probe the existing unique `friendships_pair` index directly instead
--        of a BitmapOr of two index scans.
--      - `friend_topic_allowed`: drives from the caller's profiles (at most
--        5, Index Only Scan) into `friendships_pair` instead of scanning all
--        friendships of the target profile.
--      - `friend_list`: disjoint UNION ALL removes the CASE join predicate
--        so Postgres can use clean index joins on both sides.

-- --- 1. Sync pull indexes ---------------------------------------------------

create index library_pull_idx on public.library (profile_id, synced_at, meta_id);
create index progress_pull_idx on public.progress (profile_id, synced_at, meta_id);
create index anime_links_pull_idx on public.anime_links (profile_id, synced_at, anilist);

drop index public.playlists_pull_idx;
create index playlists_pull_idx on public.playlists (profile_id, synced_at, id);
create index playlists_live_profile_idx on public.playlists (profile_id) where not deleted;

-- --- 2. Profiles covering index for RLS, caps and friends -------------------

drop index public.profiles_user_id_idx;
create index profiles_user_id_idx on public.profiles (user_id, id);

-- --- 3. Missing FK cascade partial indexes ----------------------------------

create index friendships_blocked_by_idx on public.friendships (blocked_by) where blocked_by is not null;
create index tv_sign_in_user_idx on public.tv_sign_in (user_id) where user_id is not null;

-- --- 4. TV sign-in unanswered eviction partial index ------------------------

create index tv_sign_in_unanswered_idx on public.tv_sign_in (id) where answer is null;

-- --- 5. Playlists N+1 trigger -> once-per-statement in enforce_row_caps() ---

drop trigger if exists playlists_limit on public.playlists;
drop function if exists public.enforce_playlist_limit();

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
      if n > per_account then
        raise exception '%', code
          using hint = format('An account can keep up to %s rows in %s.', per_account, tg_table_name);
      end if;
    end if;
  end loop;
  return null;
end $$;

-- --- 6. Friends RPC optimizations -------------------------------------------

-- Single unique-index lookup on friendships_pair instead of BitmapOr of two PK scans.
create or replace function public.friend_pair(x uuid, y uuid) returns public.friendships
language sql stable security definer set search_path = '' as $$
  select * from public.friendships
  where least(a, b) = least(x, y) and greatest(a, b) = greatest(x, y)
$$;

-- One scan of the profile's friendships instead of three separate count(*) queries.
create or replace function public.friend_caps(p uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  total bigint;
  accepted bigint;
  pending_out bigint;
begin
  select
    count(*),
    count(*) filter (where state = 'accepted'),
    count(*) filter (where a = p and state = 'pending')
  into total, accepted, pending_out
  from public.friendships
  where a = p or b = p;
  if total > 100 then
    raise exception 'friend_limit' using hint = 'A profile can have up to 100 friends, requests and blocks.';
  end if;
  if accepted > 50 then
    raise exception 'friend_limit' using hint = 'A profile can have up to 50 friends.';
  end if;
  if pending_out > 20 then
    raise exception 'friend_requests_limit' using hint = 'A profile can have up to 20 requests waiting for an answer.';
  end if;
end $$;

create or replace function public.friend_remove(p uuid, other uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform public.friend_own(p);
  delete from public.friendships
    where least(a, b) = least(p, other) and greatest(a, b) = greatest(p, other)
      and state <> 'blocked';
  if found then
    perform public.friend_changed(other);
  end if;
end $$;

create or replace function public.friend_block(p uuid, other uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform public.friend_own(p);
  update public.friendships set state = 'blocked', blocked_by = p, updated_at = now()
    where least(a, b) = least(p, other) and greatest(a, b) = greatest(p, other)
      and state <> 'blocked';
end $$;

create or replace function public.friend_unblock(p uuid, other uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform public.friend_own(p);
  delete from public.friendships
    where least(a, b) = least(p, other) and greatest(a, b) = greatest(p, other)
      and blocked_by = p;
end $$;

-- Disjoint UNION ALL removes the OR + CASE join predicate while joining
-- profiles once outside the union.
create or replace function public.friend_list(p uuid)
returns table (id uuid, name text, avatar text, state text, incoming boolean)
language plpgsql stable security definer set search_path = '' as $$
begin
  perform public.friend_own(p);
  return query
    select o.id, o.name, o.avatar, f.state, f.incoming
    from (
      select fs.b as other_id, fs.state, false as incoming
      from public.friendships fs
      where fs.a = p and (fs.state <> 'blocked' or fs.blocked_by = p)
      union all
      select fs.a as other_id, fs.state, true as incoming
      from public.friendships fs
      where fs.b = p and (fs.state <> 'blocked' or fs.blocked_by = p)
    ) f
    join public.profiles o on o.id = f.other_id
    order by f.state, o.name;
end $$;

-- Drive from the caller's profiles (at most 5, Index Only Scan) into the
-- unique friendships_pair index instead of scanning all friendships of `p`.
create or replace function public.friend_topic_allowed(topic text, track boolean) returns boolean
language plpgsql stable security definer set search_path = '' as $$
declare
  kind text := split_part(topic, ':', 1);
  rest text := split_part(topic, ':', 2);
  p uuid;
  mine boolean;
begin
  if kind not in ('friends', 'invites') or rest !~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' then
    return false;
  end if;
  p := rest::uuid;
  mine := exists (select 1 from public.profiles where profiles.id = p and user_id = auth.uid());
  if kind = 'invites' then
    return mine and not track;
  end if;
  if track or mine then
    return mine;
  end if;
  return exists (select 1 from public.friend_settings s where s.profile_id = p and s.show_online)
    and exists (
      select 1
      from public.profiles o
      join public.friendships f
        on least(f.a, f.b) = least(p, o.id)
       and greatest(f.a, f.b) = greatest(p, o.id)
      where o.user_id = auth.uid()
        and f.state = 'accepted'
    );
end $$;
