-- Multiplexed Friends presence: collapses up to 52 private Supabase Realtime channels
-- per online user (`invites:<me>` + `friends:<me>` + 50x `friends:<friend>`) down to a
-- SINGLE channel (`invites:<me>`) while preserving real-time online/watching/party badges,
-- instant party invites, and server-enforced privacy settings.
--
-- Existing `friends:<id>` topic RLS remains intact for rolling backward compatibility.

create table public.friend_presence (
  profile_id uuid primary key references public.profiles(id) on delete cascade,
  presence jsonb not null,
  updated_at timestamptz not null default now()
);

alter table public.friend_presence enable row level security;

-- Broadcast a compact presence update onto each accepted friend's single `invites:<other>` channel.
create function public.friend_presence_fanout(p uuid, payload jsonb) returns void
language plpgsql security definer set search_path = '' as $$
declare
  other_id uuid;
begin
  for other_id in
    select case when f.a = p then f.b else f.a end
    from public.friendships f
    where (f.a = p or f.b = p) and f.state = 'accepted'
  loop
    perform realtime.send(
      jsonb_build_object('from', p, 'presence', payload),
      'presence',
      'invites:' || other_id::text,
      true
    );
  end loop;
end $$;

-- Update (or clear with `state is null`) the caller's profile presence, enforcing
-- `friend_settings` privacy flags server-side and fanning out on each accepted friend's
-- single `invites:<other>` topic.
create function public.friend_set_presence(p uuid, state jsonb) returns void
language plpgsql security definer set search_path = '' as $$
declare
  cfg public.friend_settings;
  sanitized jsonb;
begin
  perform public.friend_own(p);
  select * into cfg from public.friend_settings where profile_id = p;
  if cfg.profile_id is null or not cfg.show_online or state is null then
    delete from public.friend_presence where profile_id = p;
    perform public.friend_presence_fanout(p, null);
    return;
  end if;
  if jsonb_typeof(state) <> 'object' then
    raise exception 'bad_presence';
  end if;
  sanitized := state || jsonb_build_object('id', p::text);
  if not cfg.show_watching then
    sanitized := sanitized - 'watching';
  end if;
  if not cfg.joinable then
    sanitized := sanitized - 'party';
  end if;
  insert into public.friend_presence(profile_id, presence, updated_at)
    values (p, sanitized, now())
    on conflict (profile_id) do update
      set presence = excluded.presence, updated_at = excluded.updated_at;
  perform public.friend_presence_fanout(p, sanitized);
end $$;

-- Pull fresh presence (<= 5 min old) for all accepted friends in one RPC call,
-- replacing up to 50 per-friend Realtime channel subscriptions.
create function public.friend_list_presence(p uuid)
returns table (id uuid, presence jsonb)
language plpgsql stable security definer set search_path = '' as $$
begin
  perform public.friend_own(p);
  return query
    select fp.profile_id, fp.presence
    from public.friendships f
    join public.friend_presence fp on fp.profile_id = case when f.a = p then f.b else f.a end
    join public.friend_settings s on s.profile_id = fp.profile_id and s.show_online
    where (f.a = p or f.b = p)
      and f.state = 'accepted'
      and fp.updated_at > now() - interval '5 minutes';
end $$;

-- Keep `friend_presence` clean when a profile hides online status or turns Friends off.
create function public.friend_settings_clear_presence() returns trigger
language plpgsql security definer set search_path = '' as $$
begin
  if tg_op = 'DELETE' or not new.show_online then
    delete from public.friend_presence where profile_id = old.profile_id;
    perform public.friend_presence_fanout(old.profile_id, null);
  end if;
  return coalesce(new, old);
end $$;

create trigger friend_settings_presence_cleanup
  after update of show_online or delete on public.friend_settings
  for each row execute function public.friend_settings_clear_presence();

revoke all on table public.friend_presence from public, anon, authenticated;
revoke all on function public.friend_presence_fanout(uuid, jsonb) from public, anon, authenticated;
revoke all on function public.friend_settings_clear_presence() from public, anon, authenticated;
revoke all on function public.friend_set_presence(uuid, jsonb) from public, anon;
revoke all on function public.friend_list_presence(uuid) from public, anon;
grant execute on function public.friend_set_presence(uuid, jsonb) to authenticated;
grant execute on function public.friend_list_presence(uuid) to authenticated;
