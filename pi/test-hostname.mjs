// Run the registered read-only Pi tool without a model, saved session or executor.
import register from "./clusterpilot.ts";
import assert from "node:assert/strict";

const tools = new Map();
register({ registerTool(tool) { tools.set(tool.name, tool); } });
const call = tools.get("clusterpilot_hostname");
const result = await call.execute("test-call", { node: "C" });
assert.deepEqual(JSON.parse(result.content[0].text), result.details);
assert.equal(result.isError, Boolean(result.details.error));
console.log(JSON.stringify(result.details));
