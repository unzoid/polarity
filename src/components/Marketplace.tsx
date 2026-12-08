import { useQueryClient } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { api } from "../lib/api";
import { MARKET_CATEGORIES, MARKETPLACE_REPO, searchMarketplace, useMarketplace, type MarketCategory } from "../lib/catalog";
import { errorMessage } from "../lib/errors";
import { useT } from "../lib/i18n";
import { keys, useAddons } from "../lib/net";
import { openSettings, useSettingsOverlay } from "../lib/settings";
import { useFormFactor } from "../lib/ui";
import { Captions, Check, Info, LayoutList, Play, type Icon } from "./icons";
import { Card } from "./settings/rows";
import { Button } from "./ui/Button";
import { SearchField } from "./ui/SearchField";

const CATEGORY_ICON: Record<MarketCategory, Icon> = { Subtitles: Captions, Streams: Play, Metadata: Info, Catalogs: LayoutList };
const CATEGORY_LABEL_KEY = {
  Subtitles: "settings.marketplace.cat.subtitles",
  Streams: "settings.marketplace.cat.streams",
  Metadata: "settings.marketplace.cat.metadata",
  Catalogs: "settings.marketplace.cat.catalogs",
} as const satisfies Record<MarketCategory, string>;

export function MarketplacePage() {
  const t = useT();
  const qc = useQueryClient();
  const { data: addons } = useAddons();
  const [query, setQuery] = useState("");
  const [installing, setInstalling] = useState<Set<string>>(() => new Set());
  const [installError, setInstallError] = useState<string | null>(null);
  const { addons: market } = useMarketplace();
  const { embedded } = useSettingsOverlay();
  const phone = useFormFactor().form === "phone";
  const openAddons = () => openSettings("addons", embedded ? { embedded: true } : undefined);

  const startInstall = (url: string) => {
    if (installing.has(url)) return;
    setInstallError(null);
    setInstalling((prev) => new Set(prev).add(url));
    api.installAddon(url)
      .then(() => { qc.invalidateQueries({ queryKey: keys.addons }); qc.invalidateQueries({ queryKey: keys.streamsAll }); }, (e: unknown) => setInstallError(errorMessage(e)))
      .finally(() => setInstalling((prev) => { const next = new Set(prev); next.delete(url); return next; }));
  };

  const installedIds = useMemo(() => new Set(addons?.map((a) => a.manifest.id)), [addons]);
  const shown = useMemo(() => searchMarketplace(market, query), [market, query]);
  const groups = MARKET_CATEGORIES.map((c) => ({ category: c, items: shown.filter((a) => a.category === c) })).filter((g) => g.items.length);
  const trimmed = query.trim();
  const searchLabel = t("settings.marketplace.searchPlaceholder");
  const searchProps = { value: query, onChange: setQuery, label: searchLabel, placeholder: searchLabel } as const;

  return (
    <div className="market">
      {phone ? <div className="fms-market-search"><SearchField look="plain" className="fms-search" data-setting="marketplace" {...searchProps} /></div> : <SearchField data-setting="marketplace" {...searchProps} />}

      {groups.map(({ category, items }) => {
        const Cat = CATEGORY_ICON[category];
        return (
          <Card title={t(CATEGORY_LABEL_KEY[category])} key={category}>
            {items.map((a) => {
              const installed = installedIds.has(a.manifestId);
              const busy = installing.has(a.install);
              const actions = (
                <span className="market-actions">
                  {a.configure && (installed || !a.setupRequired) && <Button onClick={() => void api.openExternal(a.configure!)}>{t("settings.addons.configure")}</Button>}
                  {installed ? <span className="market-installed"><Check size={15} strokeWidth={2.4} /> {t("settings.addons.installedTitle")}</span> : a.setupRequired ? (
                    <Button variant="primary" title={t("settings.marketplace.setUpTip")} onClick={() => void api.openExternal(a.configure!)}>{t("settings.marketplace.setUp")}</Button>
                  ) : (
                    <Button variant="primary" busy={busy} disabled={busy} onClick={() => startInstall(a.install)}>{t("settings.addons.installBtn")}</Button>
                  )}
                </span>
              );
              const setupNote = a.setupRequired && !installed && (
                <span className="market-about">
                  {phone ? t("settings.marketplace.setUpPhoneNote") : t("settings.marketplace.setUpDesktopNote")}{" "}
                  <button type="button" className="settings-link" onClick={openAddons}>{t("settings.addons.installUrlTitle")}</button>.
                </span>
              );
              return phone ? (
                <div className="settings-row market-row fms-market-row" key={a.manifestId}>
                  <div className="fms-market-head">
                    <Cat className="settings-row-icon" size={20} strokeWidth={1.9} />
                    <span className="fms-market-meta">
                      <span className="settings-row-title">{a.name}</span>
                      {a.author !== a.name && <span className="fms-market-author">{t("settings.marketplace.byAuthor", { author: a.author })}</span>}
                    </span>
                    {actions}
                  </div>
                  <div className="fms-market-desc"><span className="market-about">{a.about}</span>{setupNote}</div>
                </div>
              ) : (
                <div className="settings-row market-row" key={a.manifestId}>
                  <Cat className="settings-row-icon" size={20} strokeWidth={1.9} />
                  <span className="settings-row-text">
                    <span className="settings-row-title">{a.name}{a.author !== a.name && <span className="market-author"> {t("settings.marketplace.byAuthor", { author: a.author })}</span>}</span>
                    <span className="market-about">{a.about}</span>
                    {setupNote}
                  </span>
                  {actions}
                </div>
              );
            })}
          </Card>
        );
      })}

      {!groups.length && (
        <p className="market-empty">
          {trimmed ? t("settings.marketplace.emptyQuery", { query: trimmed }) : t("settings.marketplace.emptyNone")} {t("settings.marketplace.emptyUrlHint")}{" "}
          <button className="settings-link" onClick={openAddons}>{t("settings.marketplace.emptyUrlLink")}</button>.
        </p>
      )}
      {installError && <p className="settings-error" role="alert">{installError}</p>}
      <p className="settings-footer">
        {t("settings.marketplace.disclaimer")}{" "}
        <button className="settings-link" onClick={() => void api.openExternal(MARKETPLACE_REPO)}>{t("settings.marketplace.suggestLink")}</button>.
      </p>
    </div>
  );
}
