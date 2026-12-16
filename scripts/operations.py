"""Extract routes only for commands with an offline verification case."""
import ast
import re
import inspect
import json
from pathlib import Path
import textwrap
from reference_versions import (check_installed, check_interpreter,
                                require_reference_or_exit)

import oci
import oci.core
import oci.dns
import oci.identity
import oci.object_storage

ENABLED = {
    "network drg get": (oci.core.VirtualNetworkClient, "get_drg"),
    "network drg create": (oci.core.VirtualNetworkClient, "create_drg"),
    "os object get": (oci.object_storage.ObjectStorageClient, "get_object"),
    "os bucket delete": (oci.object_storage.ObjectStorageClient, "delete_bucket"),
    "dns record zone patch": (oci.dns.DnsClient, "patch_zone_records"),
    "os ns update-metadata": (oci.object_storage.ObjectStorageClient, "update_namespace_metadata"),
    "os bucket create": (oci.object_storage.ObjectStorageClient, "create_bucket"),
    "os bucket list": (oci.object_storage.ObjectStorageClient, "list_buckets"),
    "os bucket get": (oci.object_storage.ObjectStorageClient, "get_bucket"),
    "iam region list": (oci.identity.IdentityClient, "list_regions"),
    "os ns get": (oci.object_storage.ObjectStorageClient, "get_namespace"),
}


def nodes(function):
    return ast.walk(ast.parse(textwrap.dedent(inspect.getsource(function))))


def operation(client, method):
    service = next(ast.literal_eval(node.args[0]) for node in nodes(client.__init__)
                   if isinstance(node, ast.Call) and ast.unparse(node.func) == "BaseClient")
    settings = {key.value: val.value for node in nodes(client.__init__)
                if isinstance(node, ast.Dict) for key, val in zip(node.keys, node.values)
                if isinstance(key, ast.Constant) and isinstance(val, ast.Constant)}
    fields = {"response":"Empty"}
    headers = []
    query = []
    repeated = []
    path_params = []
    for node in nodes(getattr(client, method)):
        if (isinstance(node, ast.Assign) and ast.unparse(node.targets[0]) == "header_params"
                and isinstance(node.value, ast.Dict)):
            for key, value in zip(node.value.keys, node.value.values):
                if key.value.lower() in ("if-match", "if-none-match", "if-unmodified-since", "range"):
                    headers.append((key.value.lower(), ast.literal_eval(value.args[0])))
                elif key.value.lower() == "opc-compartment-id" and isinstance(value, ast.Name):
                    headers.append((key.value.lower(), value.id))
        if (isinstance(node, ast.Assign) and ast.unparse(node.targets[0]) == "path_params"
                and isinstance(node.value, ast.Dict)):
            path_params = [(k.value, v.id) for k, v in zip(node.value.keys, node.value.values)]
        if (isinstance(node, ast.Assign) and ast.unparse(node.targets[0]) == "query_params"
                and isinstance(node.value, ast.Dict)):
            for key, value in zip(node.value.keys, node.value.values):
                if isinstance(value, ast.Name):
                    source = value.id
                else:
                    # Collections wrap either required values or optional kwargs.
                    if value.func.attr == "generate_collection_format_param":
                        style = ast.literal_eval(value.args[1])
                        if style == "multi":
                            repeated.append(key.value)
                        elif style != "csv":
                            raise ValueError("unknown collection format")
                        value = value.args[0]
                    if isinstance(value, ast.Name):
                        source = value.id
                    else:
                        assert value.func.attr == "get"
                        source = ast.literal_eval(value.args[0])
                query.append((key.value, source))
        if isinstance(node, ast.Assign) and isinstance(node.value, ast.Constant):
            fields[ast.unparse(node.targets[0])] = node.value.value
        if isinstance(node, ast.keyword) and node.arg == "response_type":
            fields["response"] = ast.literal_eval(node.value)
    if method == "get_object":
        aliases = {"object_name": "name", "namespace_name": "namespace"}
        path_params = [(key, aliases.get(name, name)) for key, name in path_params]
    assert fields["method"] in ("GET", "HEAD", "POST", "PUT", "PATCH", "DELETE")
    body = []
    inputs = {
        "create_drg": oci.core.models.CreateDrgDetails,
        "patch_zone_records": oci.dns.models.PatchZoneRecordsDetails,
        "create_bucket": oci.object_storage.models.CreateBucketDetails,
        "update_namespace_metadata": oci.object_storage.models.UpdateNamespaceMetadataDetails,
    }
    if method in inputs:
        details = inputs[method]()
        body = [(wire, name, details.swagger_types[name]) for name, wire in details.attribute_map.items()]
    model = []
    model_name = fields["response"].removeprefix("list[").removesuffix("]")
    if model_name == "Drg":
        definition=oci.core.models.Drg()
    elif model_name in ("Bucket", "BucketSummary", "NamespaceMetadata", "RecordCollection"):
        definition = (oci.dns.models.Record() if model_name == "RecordCollection"
                      else getattr(oci.object_storage.models, model_name)())
    if model_name in ("Drg", "Bucket", "BucketSummary", "NamespaceMetadata", "RecordCollection"):
        model = [(wire, name.replace("_", "-"), definition.swagger_types[name])
                 for name, wire in definition.attribute_map.items()]
    # Resolve the default (IPv4) branch of the SDK's dual-stack templates.
    template = re.sub(r"\{dualStack\?[^:]*:([^}]*)\}", r"\1", settings["service_endpoint_template"])
    domain = template.removeprefix("https://").replace("{secondLevelDomain}", "{domain}").lower()
    return dict(method=fields["method"], body=body, headers=headers, model=model, path_params=path_params, service=service,
                domain=domain,
                name=method, path=settings["base_path"].rstrip("/") + fields["resource_path"],
                response=fields["response"], query=query, **({"repeated": repeated} if repeated else {}))


def store(output=None, versions=None):
    """Write the manual-route operations record.

    The default is the accepted corpus under the pinned reference.
    ``versions`` (an explicit candidate pair) plus ``output`` stage
    the same record for a not-yet-accepted candidate instead; the
    candidate gate runs before anything is written.
    """
    if versions is None:
        require_reference_or_exit(distributions=("oci",))
    else:
        check_interpreter(versions)
        check_installed(versions, distributions=("oci",))
    data = {key: operation(*args) for key, args in ENABLED.items()}
    out = (Path(output) if output is not None else
           Path(__file__).resolve().parents[1] / "data/operations.json")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8", newline="\n")
    return data


if __name__ == "__main__":
    store()
