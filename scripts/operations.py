"""Extract routes only for commands with an offline verification case."""
import ast
import inspect
import json
from pathlib import Path
import textwrap
from importlib.metadata import version

import oci

ENABLED = {
    "iam region list": (oci.identity.IdentityClient, "list_regions"),
    "os ns get": (oci.object_storage.ObjectStorageClient, "get_namespace"),
}


def nodes(function):
    return ast.walk(ast.parse(textwrap.dedent(inspect.getsource(function))))


def operation(client, method):
    settings = {key.value: val.value for node in nodes(client.__init__)
                if isinstance(node, ast.Dict) for key, val in zip(node.keys, node.values)
                if isinstance(key, ast.Constant) and isinstance(val, ast.Constant)}
    fields = {}
    for node in nodes(getattr(client, method)):
        if isinstance(node, ast.Assign) and isinstance(node.value, ast.Constant):
            fields[ast.unparse(node.targets[0])] = node.value.value
        if isinstance(node, ast.keyword) and node.arg == "response_type":
            fields["response"] = ast.literal_eval(node.value)
    assert fields["method"] == "GET"
    return dict(service=client.__module__.split(".")[1],
                domain=settings["service_endpoint_template"].split("//")[1].split(".")[0],
                name=method, path=settings["base_path"].rstrip("/") + fields["resource_path"],
                response=fields["response"])


def store():
    if version("oci") != "2.194.0":
        raise SystemExit("Expected oci 2.194.0")
    data = {key: operation(*args) for key, args in ENABLED.items()}
    out = Path(__file__).resolve().parents[1] / "data/operations.json"
    out.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    store()
