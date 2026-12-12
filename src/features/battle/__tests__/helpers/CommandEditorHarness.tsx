import { type ComponentProps } from "react";
import { CommandEditor as ActualCommandEditor } from "../../CommandEditor";
import { GRAND_CLASS_DEFINITIONS } from "./CommandEditorFixtures";



export function CommandEditor(props: ComponentProps<typeof ActualCommandEditor>) {
  const definition = GRAND_CLASS_DEFINITIONS.find(
    (candidate) => candidate.id === (props.grandClass ?? "saber"),
  );
  return <ActualCommandEditor initialEditorMode="detailed" {...props} grandClassDefinition={definition} />;
}
