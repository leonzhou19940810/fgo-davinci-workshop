import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, openExternalUrl } from "../../../tauri";
import { ApNoticePopover } from "../ApNoticePopover";
import type { ImportantNotice, NoticeFeed } from "../../../types/apNotices";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), openExternalUrl: vi.fn() }));
const item: ImportantNotice = { key: "18514-1", id: 18514, title: "最终倒计时纪念活动", kind: "ap", label: "AP 0", scope: "通关奏章IV后，主线物语 AP 降为 0", details: ["仅适用于公告列出的主线关卡"], start: 1, end: 9999999999999, period: "至2026年12月20日13:59", permanent: false, maintenance: false, status: "active" };
const feed: NoticeFeed = { items: [item], loading: false, incomplete: false, checkedAt: 1, scannedArticles: 234, historyComplete: true, message: null };
it("shows historical conditions, source and preserves data when refresh fails", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValueOnce(feed);
  vi.mocked(openExternalUrl).mockResolvedValue(undefined);
  renderWithTheme(<ApNoticePopover />);
  await user.click(screen.getByRole("button", { name: "重要公告" }));
  expect(await screen.findByText(item.scope)).toBeVisible();
  expect(screen.getByText("已检查 234 篇 · 历史检索完成")).toBeVisible();
  expect(screen.getByText(/上次更新 .+ · 软件开着时每天自动更新/)).toBeVisible();
  await user.click(screen.getByText("适用条件"));
  expect(screen.getByText(item.details[0])).toBeVisible();
  await user.click(screen.getByRole("button", { name: `查看原文：${item.title}` }));
  expect(openExternalUrl).toHaveBeenCalledWith("https://game.bilibili.com/fgo/news.html#!news/0/1/18514");
  vi.mocked(invoke).mockRejectedValueOnce(new Error("offline"));
  await user.click(screen.getByRole("button", { name: "刷新公告" }));
  expect(await screen.findByText("暂时无法更新公告，保留上次结果")).toBeVisible();
  expect(screen.getByText(item.scope)).toBeVisible();
});
it("separates future and unknown periods from currently active benefits", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValue({ ...feed, items: [item, { ...item, key: "future", scope: "未来强化经验", status: "upcoming" }, { ...item, key: "unknown", scope: "时段未知的优惠", status: "unverified", period: null }] });
  renderWithTheme(<ApNoticePopover />);
  await user.click(screen.getByRole("button", { name: "重要公告" }));
  expect(await screen.findByText("即将生效")).toBeVisible();
  expect(screen.getByText("未来强化经验")).toBeVisible();
  expect(screen.getByText("时段未知的优惠")).not.toBeVisible();
  await user.click(screen.getByText("时段待核对 · 1 项"));
  expect(screen.getByText("时段未知的优惠")).toBeVisible();
});
it("shows cached results while the older official pages are scanned", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValue({ ...feed, loading: true, historyComplete: false });
  renderWithTheme(<ApNoticePopover />);
  await user.click(screen.getByRole("button", { name: "重要公告" }));
  expect(await screen.findByText("正在回溯历史公告 · 已检查 234 篇")).toBeVisible();
  expect(screen.getByText(item.scope)).toBeVisible();
  expect(screen.getByRole("button", { name: "刷新公告" })).toBeDisabled();
});
