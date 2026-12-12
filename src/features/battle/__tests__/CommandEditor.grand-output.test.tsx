
import { useState } from "react";

import { describe,expect,it,vi } from "vitest";

import { screen } from "@testing-library/react";

import userEvent from "@testing-library/user-event";


import { renderWithTheme } from "../../../test/renderWithTheme";




import type { GrandServantConfig } from "../../../types/project";




import { CommandEditor } from "./helpers/CommandEditorHarness";

import { mockInvoke } from "./helpers/CommandEditorFixtures";

import { makeServant } from "./helpers/CommandEditorFixtures";


describe("CommandEditor pagination", () => {


  it("reports a failed Grand save without replacing the saved role", async () => {
    const onGrandServantsChange=vi.fn().mockRejectedValue(new Error("保存冠位失败"));
    mockInvoke(async()=>[]);
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode partyLineup={[makeServant(1,"甲")]} onGrandServantsChange={onGrandServantsChange} />);
    await userEvent.click(await screen.findByRole("button",{name:"选择主冠位"}));
    await userEvent.click(screen.getByRole("button",{name:"甲"}));
    await userEvent.click(screen.getByRole("button",{name:"确认更换"}));
    expect(await screen.findByRole("alert")).toHaveTextContent("保存冠位失败");
    expect(screen.getByRole("button",{name:"选择主冠位"})).toBeEnabled();
  });


  it("cancels Grand replacement without writing and disables unconfigured candidates", async () => {
    const onGrandServantsChange=vi.fn();
    mockInvoke(async()=>[]);
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode partyLineup={[makeServant(1,"甲")]} onGrandServantsChange={onGrandServantsChange} />);
    await userEvent.click(await screen.findByRole("button",{name:"选择主冠位"}));
    expect(screen.getByRole("button",{name:"位置 6 未配置从者"})).toBeDisabled();
    expect(screen.getByRole("button",{name:"确认更换"})).toBeDisabled();
    await userEvent.click(screen.getByRole("button",{name:"甲"}));
    await userEvent.click(screen.getByRole("button",{name:"取消"}));
    expect(onGrandServantsChange).not.toHaveBeenCalled();
  });


  it("configures grand servants from the advanced main output section", async () => {
    const user = userEvent.setup();
    const onGrandServantsChange = vi.fn();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        onGrandServantsChange={onGrandServantsChange}
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    await screen.findByText("冠位配置");
    await user.click(screen.getByRole("button", {name:"选择主冠位"}));
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", {name:"确认更换"}));

    expect(onGrandServantsChange).toHaveBeenCalledWith([
      { memberId: null, slotIndex: 0, servantId: 1, isSupport: false, npCard: "auto", priority: "damage", role: "main" },
    ]);
  });


  it("allows any class in the advanced grand output picker", async () => {
    const user = userEvent.setup();
    const onGrandServantsChange = vi.fn();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        grandClass="berserker"
        onGrandServantsChange={onGrandServantsChange}
        partyLineup={[
          makeServant(1, "剑阶甲", undefined, "saber"),
          makeServant(2, "狂阶乙", undefined, "berserker"),
          makeServant(3, "术阶丙", undefined, "caster"),
        ]}
      />
    );

    await screen.findByText("冠位配置");
    await user.click(screen.getByRole("button", {name:"选择主冠位"}));
    expect(screen.getByRole("button", { name: "剑阶甲" })).not.toBeDisabled();
    expect(screen.getByRole("button", { name: "术阶丙" })).not.toBeDisabled();

    await user.click(screen.getByRole("button", { name: "剑阶甲" }));
    await user.click(screen.getByRole("button", {name:"确认更换"}));

    expect(onGrandServantsChange).toHaveBeenCalledWith([
      { memberId: null, slotIndex: 0, servantId: 1, isSupport: false, npCard: "auto", priority: "damage", role: "main" },
    ]);
  });


  it("keeps persisted grand servants that do not match the selected grand class", async () => {
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        grandClass="berserker"
        grandServants={[{ slotIndex: 0, npCard: "auto", priority: "damage" }]}
        partyLineup={[
          makeServant(1, "剑阶甲", undefined, "saber"),
          makeServant(2, "狂阶乙", undefined, "berserker"),
          makeServant(3, "术阶丙", undefined, "caster"),
        ]}
      />
    );

    await screen.findByText("冠位配置");

    expect(screen.getByRole("button", { name: "主冠位：剑阶甲" })).toBeInTheDocument();
  });


  it("adds a second grand output servant without class restriction", async () => {
    const user = userEvent.setup();
    const onGrandServantsChange = vi.fn();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        grandClass="berserker"
        grandServants={[{ slotIndex: 0, npCard: "auto", priority: "damage" }]}
        onGrandServantsChange={onGrandServantsChange}
        partyLineup={[
          makeServant(1, "剑阶甲", undefined, "saber"),
          makeServant(2, "狂阶乙", undefined, "berserker"),
          makeServant(3, "术阶丙", undefined, "caster"),
        ]}
      />
    );

    await screen.findByText("冠位配置");
    expect(screen.getByRole("button", { name: "主冠位：剑阶甲" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", {name:"选择副冠位"}));
    expect(screen.getByRole("button", { name: "狂阶乙" })).not.toBeDisabled();

    await user.click(screen.getByRole("button", { name: "狂阶乙" }));
    await user.click(screen.getByRole("button", {name:"确认更换"}));

    expect(onGrandServantsChange).toHaveBeenCalledWith([
      { memberId: null, slotIndex: 0, servantId: null, isSupport: false, npCard: "auto", priority: "damage", role: "main" },
      { memberId: null, slotIndex: 1, servantId: 2, isSupport: false, npCard: "auto", priority: "damage", role: "deputy" },
    ]);
  });


  it("assigns explicit single and aoe roles for lancer grand servants", async () => {
    const user = userEvent.setup();
    const onGrandServantsChange = vi.fn();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") return [];
      if (cmd === "get_servant_face_path") return null;
      return [];
    });

    function LancerHarness() {
      const [grandServants, setGrandServants] = useState<GrandServantConfig[]>([]);
      return (
        <CommandEditor
          projectId="project_1"
          advancedMode
          grandClass="lancer"
          grandServants={grandServants}
          onGrandServantsChange={(next) => {
            onGrandServantsChange(next);
            setGrandServants(next);
          }}
          partyLineup={[
            makeServant(1, "单体甲", "buster", "lancer"),
            makeServant(2, "光炮乙", "arts", "lancer"),
            makeServant(3, "丙"),
          ]}
        />
      );
    }

    renderWithTheme(<LancerHarness />);
    expect(await screen.findByRole("button", { name: "选择单体冠位" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "选择光炮冠位" })).toBeInTheDocument();
    expect(screen.queryByText("主")).not.toBeInTheDocument();
    expect(screen.queryByText("副")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", {name:"选择单体冠位"}));
    await user.click(screen.getByRole("button", { name: "单体甲" }));
    await user.click(screen.getByRole("button", {name:"确认更换"}));
    expect(screen.getByRole("button", { name: "单体冠位：单体甲" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", {name:"选择光炮冠位"}));
    await user.click(screen.getByRole("button", { name: "光炮乙" }));
    await user.click(screen.getByRole("button", {name:"确认更换"}));
    expect(screen.getByRole("button", { name: "光炮冠位：光炮乙" })).toBeInTheDocument();
    expect(onGrandServantsChange).toHaveBeenLastCalledWith([
      expect.objectContaining({ slotIndex: 0, role: "single" }),
      expect.objectContaining({ slotIndex: 1, role: "aoe" }),
    ]);

    await user.click(screen.getByRole("button", { name: "单体冠位：单体甲" }));
    expect(screen.queryByRole("combobox", { name: "出卡策略" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "设为主" })).not.toBeInTheDocument();
  });


  it("shows inferred NP color for automatic grand servant settings", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        grandServants={[{ slotIndex: 0, npCard: "auto", priority: "damage" }]}
        partyLineup={[
          makeServant(1, "甲", "buster"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    expect(await screen.findByRole("combobox", { name: "主冠位宝具颜色" })).toHaveTextContent("自动读取（红）");

    await user.click(screen.getByRole("button", { name: "主冠位：甲" }));
    await user.click(screen.getByRole("combobox", { name: "宝具颜色" }));

    expect(await screen.findByRole("option", { name: "自动读取（红）" })).toBeInTheDocument();
  });
});
