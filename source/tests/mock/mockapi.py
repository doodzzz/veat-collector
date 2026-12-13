#!/usr/bin/env python3
"""Mock REST APIs for the VEAT Collector JSON API sources (development and tests only).

Serves a small, synthetic VCF 9 world over HTTPS so `veat-collector collect --source <x>` can be
exercised without a lab: NSX Manager, SDDC Manager, VCF Automation, Avi Load Balancer,
VCF Protection and Recovery (Site Recovery Manager + vSphere Replication) and
VCF Operations for logs. Every name and address is invented (corp.example, RFC 5737/1918).

    python3 tests/mock/mockapi.py --product nsx --port 9443
    veat-collector collect --source nsx -i list.csv -o out --bypass-ssl-check

The answers follow the published API shapes (field names, paging styles) closely enough for the
collector's readers; they are not a full emulation. Any account signs in except the user
`wrong`, which is refused; `--deny PATH` (repeatable) answers 403 for a path prefix.
"""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import json
import os
import re
import ssl
import sys
import tempfile
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

NOW = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
D = "corp.example"


def u(seed: str) -> str:
    return str(uuid.uuid5(uuid.NAMESPACE_DNS, seed))


def ms(days: float) -> int:
    return int((NOW + dt.timedelta(days=days)).timestamp() * 1000)


def iso(days: float) -> str:
    return (NOW + dt.timedelta(days=days)).strftime("%Y-%m-%dT%H:%M:%S.000Z")


# ---------------------------------------------------------------- certificates

def make_cert(cn: str, days_left: int, issuer: str = "corp-ROOT-CA") -> str:
    try:
        from cryptography import x509
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import ec
        from cryptography.x509.oid import NameOID
    except ImportError:  # the readers cope without certificates
        return ""
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, cn), x509.NameAttribute(NameOID.ORGANIZATION_NAME, "corp.example")])
    iss = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, issuer)])
    start = NOW - dt.timedelta(days=max(400, 30 - days_left))
    end = NOW + dt.timedelta(days=days_left)
    c = (x509.CertificateBuilder().subject_name(name).issuer_name(iss).public_key(key.public_key()).serial_number(x509.random_serial_number())
         .not_valid_before(start).not_valid_after(end).sign(key, hashes.SHA256()))
    return c.public_bytes(serialization.Encoding.PEM).decode()


# ---------------------------------------------------------------- the world

HOSTS = {  # cluster -> hosts (named like the VEAT demo vCenter vcsa01.corp.example)
    "RUH-MGMT-01": [f"ruh-esx-mgmt01{i:02d}.{D}" for i in range(1, 5)],
    "RUH-PROD-01": [f"ruh-esx-prod01{i:02d}.{D}" for i in range(1, 13)],
    "RUH-PROD-02": [f"ruh-esx-prod02{i:02d}.{D}" for i in range(1, 9)],
    "ruh-w01-cl01": [f"ruh-w01-esx{i:02d}.{D}" for i in range(1, 5)],
    "ruh-w01-cl02": [f"ruh-w01-esx{i:02d}.{D}" for i in range(5, 9)],
}
M01 = ["RUH-MGMT-01", "RUH-PROD-01", "RUH-PROD-02"]
W01 = ["ruh-w01-cl01", "ruh-w01-cl02"]


def host_ip(h: str, net: int) -> str:
    keys = [x for c in HOSTS.values() for x in c]
    return f"10.20.{net}.{100 + keys.index(h)}"


def nsx_world() -> dict:
    """Routes of the management domain NSX Manager (ruh-nsxmgr)."""
    r: dict = {}
    cm = u("cm-vcsa01")
    nodes = [dict(node_uuid=u(f"nsx{i}"), fqdn=f"ruh-nsxmgr0{i}.{D}", status="JOINED",
                  entities=[dict(entity_type="MANAGER", ip_address=f"10.20.10.1{i}"), dict(entity_type="CONTROLLER", ip_address=f"10.20.10.1{i}")]) for i in range(1, 4)]
    r["/api/v1/node/version"] = dict(node_version="9.0.1.0.24952110", product_version="9.0.1.0.24952110")
    r["/api/v1/cluster"] = dict(cluster_id=u("nsx-cluster"), nodes=nodes)
    r["/api/v1/cluster/status"] = dict(detailed_cluster_status=dict(overall_status="STABLE"), mgmt_cluster_status=dict(status="STABLE"), control_cluster_status=dict(status="STABLE"))
    r["/api/v1/cluster/api-virtual-ip"] = dict(ip_address="10.20.10.10", force_fqdn=f"ruh-nsxmgr.{D}")
    r["/api/v1/node"] = dict(hostname="ruh-nsxmgr01", timezone="Asia/Riyadh")
    r["/api/v1/node/services/ntp"] = dict(service_name="ntp", service_properties=dict(servers=[f"ntp1.{D}", f"ntp2.{D}"], start_on_boot=True))
    r["/api/v1/node/network/name-servers"] = dict(name_servers=["10.20.0.53", "10.20.0.54"])
    r["/api/v1/node/network/search-domains"] = dict(search_domains=[D])
    r["/api/v1/configs/management"] = dict(publish_fqdns=True)
    r["/api/v1/cluster/backups/config"] = dict(backup_enabled=True, backup_schedule=dict(resource_type="IntervalBackupSchedule", seconds_between_backups=3600),
                                               remote_file_server=dict(server=f"backup01.{D}", port=22, directory_path="/backups/nsx",
                                                                       protocol=dict(protocol_name="sftp", ssh_fingerprint="SHA256:abc", authentication_scheme=dict(username="nsxbackup", password="secret"))),
                                               passphrase="secret-passphrase", inventory_summary_interval=240)
    r["/api/v1/cluster/backups/history"] = dict(cluster_backup_statuses=[dict(start_time=ms(-1.1), end_time=ms(-1.09), success=True), dict(start_time=ms(-0.1), end_time=ms(-0.09), success=True)])
    r["/api/v1/node/aaa/providers/vidm"] = dict(vidm_enable=False)
    r["/api/v1/node/services/syslog/exporters"] = dict(results=[dict(exporter_name="ops-logs", server=f"ops-logs01.{D}", port=514, protocol="UDP", level="INFO")])
    r["/api/v1/fabric/compute-managers"] = [dict(id=cm, display_name=f"vcsa01.{D}", server=f"vcsa01.{D}", origin_type="vCenter", set_as_oidc_provider=True,
                                                create_service_account=True, access_level_for_oidc="FULL", multi_nsx=False,
                                                credential=dict(credential_type="UsernamePasswordLoginCredential", username="svc-nsx@vsphere.local", password="x", thumbprint="AB:CD:EF"))]
    r[f"/api/v1/fabric/compute-managers/{cm}/status"] = dict(connection_status="UP", registration_status="REGISTERED", version="9.0.1")
    coll = []
    disc = []
    for i, c in enumerate(M01):
        ext = f"domain-c{1001 + i}:{cm}"
        coll.append(dict(external_id=ext, display_name=c, origin_id=cm))
        for h in HOSTS[c]:
            disc.append(dict(external_id=u("disc" + h), display_name=h, parent_compute_collection=ext, ip_addresses=[host_ip(h, 11)]))
    r["/api/v1/fabric/compute-collections"] = coll
    r["/api/v1/fabric/discovered-nodes"] = disc
    ep = "/policy/api/v1/infra/sites/default/enforcement-points/default"
    tz_o = dict(id="tz-overlay", unique_id=u("tz-overlay"), display_name="nsx-overlay-transportzone", tz_type="OVERLAY_BACKED", is_default=True, path=f"/infra/sites/default/enforcement-points/default/transport-zones/tz-overlay")
    tz_v = dict(id="tz-vlan", unique_id=u("tz-vlan"), display_name="ruh-edge-vlan-tz", tz_type="VLAN_BACKED", is_default=False, uplink_teaming_policy_names=["uplink-1-only", "uplink-2-only"], path=f"/infra/sites/default/enforcement-points/default/transport-zones/tz-vlan")
    r[f"{ep}/transport-zones"] = [tz_o, tz_v]
    hsp = "/infra/host-switch-profiles"
    r["/policy/api/v1/infra/host-switch-profiles"] = [
        dict(id="ruh-host-uplink", display_name="ruh-host-uplink-profile", path=f"{hsp}/ruh-host-uplink", resource_type="PolicyUplinkHostSwitchProfile", transport_vlan=1614, mtu=9000,
             teaming=dict(policy="LOADBALANCE_SRCID", active_list=[dict(uplink_name="uplink-1", uplink_type="PNIC"), dict(uplink_name="uplink-2", uplink_type="PNIC")])),
        dict(id="ruh-edge-uplink", display_name="ruh-edge-uplink-profile", path=f"{hsp}/ruh-edge-uplink", resource_type="PolicyUplinkHostSwitchProfile", transport_vlan=1615, mtu=9000,
             teaming=dict(policy="FAILOVER_ORDER", active_list=[dict(uplink_name="uplink-1")], standby_list=[dict(uplink_name="uplink-2")]),
             named_teamings=[dict(name="uplink-1-only", policy="FAILOVER_ORDER", active_list=[dict(uplink_name="uplink-1")]), dict(name="uplink-2-only", policy="FAILOVER_ORDER", active_list=[dict(uplink_name="uplink-2")])]),
        dict(id="lldp-send", display_name="LLDP [Send Packet Enabled]", path=f"{hsp}/lldp-send", resource_type="PolicyLldpHostSwitchProfile", send_enabled=True),
    ]
    r["/policy/api/v1/infra/ip-pools"] = [dict(id="ruh-host-tep", display_name="ruh-host-tep-pool", path="/infra/ip-pools/ruh-host-tep"), dict(id="ruh-edge-tep", display_name="ruh-edge-tep-pool", path="/infra/ip-pools/ruh-edge-tep")]
    r["/policy/api/v1/infra/ip-pools/ruh-host-tep/ip-subnets"] = [dict(display_name="host-tep-subnet", resource_type="IpAddressPoolStaticSubnet", cidr="172.16.14.0/24", gateway_ip="172.16.14.1", allocation_ranges=[dict(start="172.16.14.10", end="172.16.14.200")])]
    r["/policy/api/v1/infra/ip-pools/ruh-edge-tep/ip-subnets"] = [dict(display_name="edge-tep-subnet", resource_type="IpAddressPoolStaticSubnet", cidr="172.16.15.0/24", gateway_ip="172.16.15.1", allocation_ranges=[dict(start="172.16.15.10", end="172.16.15.50")])]
    tnp_path = "/infra/host-transport-node-profiles/ruh-m01-tnp"
    hs = dict(host_switch_name="DSwitch-RUH-Mgmt", host_switch_id="50 2a 7f 11 9c 3d", host_switch_type="VDS", host_switch_mode="STANDARD",
              transport_zone_endpoints=[dict(transport_zone_id=tz_o["path"])], host_switch_profile_ids=[dict(key="UplinkHostSwitchProfile", value=f"{hsp}/ruh-host-uplink"), dict(key="LldpHostSwitchProfile", value=f"{hsp}/lldp-send")],
              uplinks=[dict(uplink_name="uplink-1", vds_uplink_name="uplink1"), dict(uplink_name="uplink-2", vds_uplink_name="uplink2")],
              ip_assignment_spec=dict(resource_type="StaticIpPoolSpec", ip_pool_id="/infra/ip-pools/ruh-host-tep"))
    r["/policy/api/v1/infra/host-transport-node-profiles"] = [dict(id="ruh-m01-tnp", display_name="ruh-m01-tnp", path=tnp_path, host_switch_spec=dict(host_switches=[hs]))]
    r[f"{ep}/transport-node-collections"] = [dict(id=f"tnc-{i}", compute_collection_id=c["external_id"], transport_node_profile_id=tnp_path) for i, c in enumerate(coll)]
    htn, states = [], []
    k = 10
    for c in M01:
        for h in HOSTS[c]:
            tid = u("tn" + h)
            htn.append(dict(id=tid, display_name=h, node_deployment_info=dict(fqdn=h, ip_addresses=[host_ip(h, 11)], os_type="ESXI", os_version="9.0.1.0", discovered_node_id=u("disc" + h)),
                            host_switch_spec=dict(host_switches=[hs])))
            bad = h.endswith("prod0112." + D)
            states.append(dict(transport_node_id=tid, state="partial_success" if bad else "success", node_deployment_state=dict(state="NODE_READY"),
                               host_switch_states=[dict(host_switch_name="DSwitch-RUH-Mgmt", endpoints=[dict(ip=f"172.16.14.{k}", device_name="vmk10"), dict(ip=f"172.16.14.{k + 1}", device_name="vmk11")])]))
            k += 2
    edges = []
    for i in (1, 2):
        eid = u(f"edge{i}")
        edges.append(dict(id=eid, node_id=eid, display_name=f"ruh-edge0{i}",
                          node_deployment_info=dict(resource_type="EdgeNode", node_settings=dict(hostname=f"ruh-edge0{i}.{D}", dns_servers=["10.20.0.53"], ntp_servers=[f"ntp1.{D}"], search_domains=[D], enable_ssh=False),
                                                    deployment_config=dict(form_factor="LARGE", vm_deployment_config=dict(vc_id=cm, compute_id="domain-c1001", storage_id="datastore-201", management_network_id="dvportgroup-301",
                                                                                                                      data_network_ids=["dvportgroup-311", "dvportgroup-312"], management_port_subnets=[dict(ip_addresses=[f"10.20.10.2{i}"], prefix_length=24)],
                                                                                                                      default_gateway_addresses=["10.20.10.1"]))),
                          host_switch_spec=dict(host_switches=[dict(host_switch_name="nsxDefaultHostSwitch", pnics=[dict(device_name="fp-eth0", uplink_name="uplink-1"), dict(device_name="fp-eth1", uplink_name="uplink-2")],
                                                                    transport_zone_endpoints=[dict(transport_zone_id=tz_o["unique_id"]), dict(transport_zone_id=tz_v["unique_id"])],
                                                                    host_switch_profile_ids=[dict(key="UplinkHostSwitchProfile", value=f"{hsp}/ruh-edge-uplink")])])))
        states.append(dict(transport_node_id=eid, state="success", node_deployment_state=dict(state="NODE_READY"), host_switch_states=[dict(endpoints=[dict(ip=f"172.16.15.1{i}")])]))
    r[f"{ep}/host-transport-nodes"] = htn
    r["/api/v1/transport-nodes/state"] = states
    r["/api/v1/transport-nodes"] = edges
    ec = u("edge-cluster-1")
    r["/api/v1/edge-clusters"] = [dict(id=ec, display_name="RUH-EDGE-CL01", deployment_type="VIRTUAL_MACHINE", member_node_type="EDGE_NODE",
                                       members=[dict(transport_node_id=e["id"], member_index=i) for i, e in enumerate(edges)])]
    ecp = f"/infra/sites/default/enforcement-points/default/edge-clusters/{ec}"
    t0 = dict(id="ruh-t0-01", display_name="ruh-t0-01", path="/infra/tier-0s/ruh-t0-01", ha_mode="ACTIVE_ACTIVE", failover_mode="NON_PREEMPTIVE", transit_subnets=["100.64.0.0/16"], internal_transit_subnets=["169.254.0.0/24"])
    vrf = dict(id="ruh-t0-vrf-cairo", display_name="ruh-t0-vrf-cairo", path="/infra/tier-0s/ruh-t0-vrf-cairo", ha_mode="ACTIVE_ACTIVE", vrf_config=dict(tier0_path=t0["path"], route_distinguisher="65010:100"))
    r["/policy/api/v1/infra/tier-0s"] = [t0, vrf]
    for g in (t0, vrf):
        lsp = f"{g['path']}/locale-services/default"
        r[f"/policy/api/v1{g['path']}/locale-services"] = [dict(id="default", path=lsp, edge_cluster_path=ecp, preferred_edge_paths=[],
                                                               route_redistribution_config=dict(redistribution_rules=[dict(name="default", route_redistribution_types=["TIER0_CONNECTED", "TIER1_CONNECTED", "TIER1_NAT"])]))]
        r[f"/policy/api/v1{lsp}/bgp"] = dict(enabled=True, local_as_num="65010", ecmp=True, inter_sr_ibgp=True, graceful_restart_config=dict(mode="HELPER_ONLY"))
        if g is t0:
            ifs = []
            for e, edge in enumerate(edges, start=1):
                for up in (1, 2):
                    ifs.append(dict(display_name=f"edge0{e}-uplink{up}", type="EXTERNAL", subnets=[dict(ip_addresses=[f"192.168.10{up - 1}.{e + 1}"], prefix_len=24)],
                                    edge_path=f"{ecp}/edge-nodes/{edge['id']}", segment_path=f"/infra/segments/ruh-edge-uplink{up}", mtu=9000, urpf_mode="STRICT"))
            r[f"/policy/api/v1{lsp}/interfaces"] = ifs
            r[f"/policy/api/v1{lsp}/bgp/neighbors"] = [dict(display_name=f"tor-{n}", neighbor_address=f"192.168.10{n - 1}.1", remote_as_num="65000", source_addresses=[f"192.168.10{n - 1}.2", f"192.168.10{n - 1}.3"],
                                                            bfd=dict(enabled=True, interval=500, multiple=3), keep_alive_time=4, hold_down_time=12, maximum_hop_limit=1, password="bgp-secret") for n in (1, 2)]
        else:
            r[f"/policy/api/v1{lsp}/interfaces"] = []
            r[f"/policy/api/v1{lsp}/bgp/neighbors"] = []
    r["/policy/api/v1/infra/tier-0s/ruh-t0-01/static-routes"] = [dict(display_name="default", network="0.0.0.0/0", next_hops=[dict(ip_address="192.168.100.1", admin_distance=250), dict(ip_address="192.168.101.1", admin_distance=250)])]
    r["/policy/api/v1/infra/tier-0s/ruh-t0-vrf-cairo/static-routes"] = []
    t1s = [dict(id="ruh-t1-mgmt", display_name="ruh-t1-mgmt", path="/infra/tier-1s/ruh-t1-mgmt", tier0_path=t0["path"], failover_mode="NON_PREEMPTIVE", ha_mode="ACTIVE_STANDBY",
                route_advertisement_types=["TIER1_CONNECTED", "TIER1_NAT"], pool_allocation="ROUTING"),
           dict(id="ruh-t1-avi", display_name="ruh-t1-avi", path="/infra/tier-1s/ruh-t1-avi", tier0_path=t0["path"], failover_mode="NON_PREEMPTIVE", ha_mode="ACTIVE_STANDBY",
                route_advertisement_types=["TIER1_CONNECTED", "TIER1_LB_VIP"], pool_allocation="LB_SMALL")]
    r["/policy/api/v1/infra/tier-1s"] = t1s
    for t in t1s:
        r[f"/policy/api/v1{t['path']}/locale-services"] = [dict(id="default", path=f"{t['path']}/locale-services/default", edge_cluster_path=ecp)]
    r["/policy/api/v1/infra/tier-1s/ruh-t1-mgmt/nat/USER/nat-rules"] = [dict(display_name="snat-xreg", action="SNAT", sequence_number=10, source_network="10.20.80.0/24", translated_network="203.0.113.5", firewall_match="MATCH_INTERNAL_ADDRESS", enabled=True, logging=False)]
    r["/policy/api/v1/infra/tier-1s/ruh-t1-avi/nat/USER/nat-rules"] = []
    r["/policy/api/v1/infra/tier-0s/ruh-t0-01/nat/USER/nat-rules"] = []
    r["/policy/api/v1/infra/tier-0s/ruh-t0-vrf-cairo/nat/USER/nat-rules"] = []
    segs = [dict(id="ruh-edge-uplink1", display_name="ruh-edge-uplink1", path="/infra/segments/ruh-edge-uplink1", type="DISCONNECTED", transport_zone_path=tz_v["path"], vlan_ids=["2711"], advanced_config=dict(uplink_teaming_policy_name="uplink-1-only"), admin_state="UP"),
            dict(id="ruh-edge-uplink2", display_name="ruh-edge-uplink2", path="/infra/segments/ruh-edge-uplink2", type="DISCONNECTED", transport_zone_path=tz_v["path"], vlan_ids=["2712"], advanced_config=dict(uplink_teaming_policy_name="uplink-2-only"), admin_state="UP")]
    for name, gw, net, vni in (("ruh-xreg-seg01", "ruh-t1-mgmt", "10.20.80.1/24", 71680), ("ruh-avi-mgmt", "ruh-t1-avi", "10.20.81.1/24", 71681), ("ruh-web", "ruh-t1-mgmt", "10.30.1.1/24", 71682), ("ruh-app", "ruh-t1-mgmt", "10.30.2.1/24", 71683)):
        segs.append(dict(id=name, display_name=name, path=f"/infra/segments/{name}", type="ROUTED", transport_zone_path=tz_o["path"], connectivity_path=f"/infra/tier-1s/{gw}",
                         subnets=[dict(gateway_address=net)], replication_mode="MTEP", admin_state="UP", overlay_id=vni))
    r["/policy/api/v1/infra/segments"] = segs
    r["/policy/api/v1/infra/gateway-connections"] = [dict(id="ruh-internet", display_name="ruh-internet-conn", path="/infra/gateway-connections/ruh-internet", tier0_path=t0["path"], aggregate_routes=["203.0.113.0/24"])]
    r["/policy/api/v1/infra/distributed-vlan-connections"] = [dict(id="ruh-shared-vlan", display_name="ruh-shared-vlan", path="/infra/distributed-vlan-connections/ruh-shared-vlan", vlan_id=2800, gateway_addresses=["10.28.0.1/24"])]
    r["/policy/api/v1/infra/ip-blocks"] = [dict(id="ruh-external", display_name="ruh-external-block", path="/infra/ip-blocks/ruh-external", cidr="203.0.113.0/24", visibility="EXTERNAL"),
                                           dict(id="ruh-private-tgw", display_name="ruh-private-tgw-block", path="/infra/ip-blocks/ruh-private-tgw", cidr="10.240.0.0/16", visibility="PRIVATE")]
    projects = [dict(id="default", display_name="Default", short_id="default", path="/orgs/default/projects/default", tier_0s=[t0["path"]]),
                dict(id="tenant-cairo", display_name="Tenant-Cairo", short_id="cairo", path="/orgs/default/projects/tenant-cairo", tier_0s=[t0["path"]],
                     site_infos=[dict(edge_cluster_paths=[ecp])], external_ipv4_blocks=["/infra/ip-blocks/ruh-external"], tgw_external_connections=["/infra/gateway-connections/ruh-internet"], activate_default_dfw_rules=True),
                dict(id="tenant-alex", display_name="Tenant-Alex", short_id="alex", path="/orgs/default/projects/tenant-alex", tier_0s=[t0["path"]], external_ipv4_blocks=["/infra/ip-blocks/ruh-external"], activate_default_dfw_rules=True)]
    r["/policy/api/v1/orgs/default/projects"] = projects
    for p in projects:
        pp = f"/policy/api/v1{p['path']}"
        tgw = dict(id="default", display_name="default", path=f"{p['path']}/transit-gateways/default", is_default=True, transit_subnets=["100.65.0.0/16"])
        r[f"{pp}/transit-gateways"] = [tgw] if p["id"] != "default" else []
        r[f"/policy/api/v1{tgw['path']}/attachments"] = [dict(display_name="internet", connection_path="/infra/gateway-connections/ruh-internet")]
        prof = dict(id="default", display_name="default", path=f"{p['path']}/vpc-connectivity-profiles/default", transit_gateway_path=tgw["path"], external_ip_blocks=["/infra/ip-blocks/ruh-external"],
                    private_tgw_ip_blocks=["/infra/ip-blocks/ruh-private-tgw"], service_gateway=dict(enable=True, nat_config=dict(enable_default_snat=True)), is_default=True)
        r[f"{pp}/vpc-connectivity-profiles"] = [prof] if p["id"] != "default" else []
        r[f"{pp}/infra/ip-blocks"] = []
        vpcs = []
        if p["id"] == "tenant-cairo":
            vpcs = ["Cairo-vpc-01", "Cairo-vpc-02"]
        elif p["id"] == "tenant-alex":
            vpcs = ["Alex-vpc-01"]
        vlist = []
        for vi, vn in enumerate(vpcs):
            vp = f"{p['path']}/vpcs/{vn.lower()}"
            vlist.append(dict(id=vn.lower(), display_name=vn, short_id=vn.lower()[:8], path=vp, private_ips=[f"10.{100 + vi}.0.0/16"], load_balancer_vpc_endpoint=dict(enabled=vi == 0), ip_address_type="IPV4"))
            r[f"/policy/api/v1{vp}/attachments"] = [dict(display_name="default", vpc_connectivity_profile=prof["path"])]
            r[f"/policy/api/v1{vp}/subnets"] = [dict(display_name="web", access_mode="Public", ip_addresses=[f"203.0.113.{16 * (vi + 1)}/28"], ipv4_subnet_size=16, subnet_dhcp_config=dict(mode="DHCP_SERVER")),
                                                 dict(display_name="app", access_mode="Private", ip_addresses=[f"10.{100 + vi}.1.0/24"], ipv4_subnet_size=256, subnet_dhcp_config=dict(mode="DHCP_DEACTIVATED")),
                                                 dict(display_name="db", access_mode="Private_TGW", ip_addresses=[f"10.240.{vi + 1}.0/24"], ipv4_subnet_size=256)]
        r[f"{pp}/vpcs"] = vlist
    dfw = [dict(id="infra", display_name="Infrastructure", path="/infra/domains/default/security-policies/infra", category="Infrastructure", sequence_number=10, stateful=True, tcp_strict=True),
           dict(id="app-web", display_name="Web tier", path="/infra/domains/default/security-policies/app-web", category="Application", sequence_number=100, stateful=True, scope=["/infra/domains/default/groups/grp-web"]),
           dict(id="default-layer3", display_name="Default Layer3 Section", path="/infra/domains/default/security-policies/default-layer3", category="Application", sequence_number=999999, stateful=True)]
    r["/policy/api/v1/infra/domains/default/security-policies"] = dfw
    r["/policy/api/v1/infra/domains/default/security-policies/infra/rules"] = [
        dict(display_name="Allow DNS", sequence_number=1, source_groups=["ANY"], destination_groups=["/infra/domains/default/groups/grp-dns"], services=["/infra/services/DNS", "/infra/services/DNS-UDP"], action="ALLOW", direction="IN_OUT", logged=False, rule_id=1001),
        dict(display_name="Allow NTP", sequence_number=2, source_groups=["ANY"], destination_groups=["/infra/domains/default/groups/grp-ntp"], services=["/infra/services/NTP"], action="ALLOW", direction="IN_OUT", logged=False, rule_id=1002)]
    r["/policy/api/v1/infra/domains/default/security-policies/app-web/rules"] = [
        dict(display_name="Web from any", sequence_number=1, source_groups=["ANY"], destination_groups=["/infra/domains/default/groups/grp-web"], services=["/infra/services/HTTPS"], action="ALLOW", direction="IN", logged=True, rule_id=2001)]
    r["/policy/api/v1/infra/domains/default/security-policies/default-layer3/rules"] = [
        dict(display_name="Default Rule", sequence_number=1, source_groups=["ANY"], destination_groups=["ANY"], services=["ANY"], action="DROP", direction="IN_OUT", logged=True, rule_id=2)]
    r["/policy/api/v1/infra/domains/default/gateway-policies"] = [dict(id="t0-edge", display_name="ruh-t0-01 edge policy", path="/infra/domains/default/gateway-policies/t0-edge", category="LocalGatewayRules")]
    r["/policy/api/v1/infra/domains/default/gateway-policies/t0-edge/rules"] = [dict(display_name="Block telnet", sequence_number=1, source_groups=["ANY"], destination_groups=["ANY"], services=["/infra/services/TELNET"], scope=[t0["path"]], action="REJECT", logged=True, rule_id=3001)]
    r["/policy/api/v1/infra/domains/default/groups"] = [dict(display_name="grp-dns", expression=[dict(resource_type="IPAddressExpression", ip_addresses=["10.20.0.53", "10.20.0.54"])]),
                                                        dict(display_name="grp-ntp", expression=[dict(resource_type="IPAddressExpression", ip_addresses=["10.20.0.123"])]),
                                                        dict(display_name="grp-web", expression=[dict(resource_type="Condition", member_type="VirtualMachine", key="Tag", operator="EQUALS", value="tier|web")])]
    certs = []
    for name, cn, days in (("ruh-nsxmgr-vip", f"ruh-nsxmgr.{D}", 700), ("ruh-nsxmgr01", f"ruh-nsxmgr01.{D}", 699), ("ruh-nsxmgr02", f"ruh-nsxmgr02.{D}", 698), ("ruh-nsxmgr03", f"ruh-nsxmgr03.{D}", 25)):
        certs.append(dict(id=u(name), display_name=name, pem_encoded=make_cert(cn, days), private_key="-----BEGIN PRIVATE KEY-----x", used_by=[dict(node_id=name, service_types=["API", "MGMT_CLUSTER"])]))
    r["/api/v1/trust-management/certificates"] = certs
    r["/api/v1/licenses"] = dict(results=[dict(license_key="AAAAA-BBBBB-CCCCC-DDDDD-12345", description="NSX for VMware Cloud Foundation", capacity_type="CORE", quantity=512, expiry=0, is_eval=False, is_expired=False, product_version="9")])
    r["/api/v1/aaa/role-bindings"] = [dict(name="admin", type="local_user", identity_source_type="LOCAL", roles=[dict(role="enterprise_admin")]),
                                      dict(name="audit", type="local_user", identity_source_type="LOCAL", roles=[dict(role="auditor")]),
                                      dict(name=f"vcf-admins@{D}", type="remote_group", identity_source_type="LDAP", roles=[dict(role="enterprise_admin")]),
                                      dict(name=f"cairo-netops@{D}", type="remote_group", identity_source_type="LDAP", roles_for_paths=[dict(path="/orgs/default/projects/tenant-cairo", roles=[dict(role="project_admin")])])]
    r["/policy/api/v1/aaa/ldap-identity-sources"] = dict(results=[dict(display_name=D, resource_type="ActiveDirectoryIdentitySource", domain_name=D, base_dn="DC=corp,DC=example",
                                                                       ldap_servers=[dict(url=f"ldaps://dc01.{D}:636", bind_identity="svc-nsx-ldap", password="x")])])
    r["/api/v1/alarms"] = [dict(feature_name="certificates", event_type="certificate_expiration_approaching", severity="MEDIUM", node_display_name="ruh-nsxmgr03", entity_id=u("ruh-nsxmgr03"),
                                description="Certificate ruh-nsxmgr03 expires in 25 days.", last_reported_time=ms(-0.2), status="OPEN"),
                           dict(feature_name="edge_health", event_type="edge_datapath_memory_usage_high", severity="HIGH", node_display_name="ruh-edge02", entity_id=edges[1]["id"],
                                description="Datapath memory usage on edge ruh-edge02 is above 90%.", last_reported_time=ms(-0.05), status="OPEN")]
    return r


def sddcm_world() -> dict:
    r: dict = {}
    mgr = dict(id=u("sddcm"), fqdn=f"ruh-sddc-manager.{D}", ipAddress="10.20.10.5", version="9.0.1.0-24962180", domain=dict(id=u("dom-m01")))
    r["/v1/sddc-managers"] = dict(elements=[mgr])
    r["/v1/vcf-services"] = dict(elements=[dict(id=u(s), name=s, version="9.0.1.0", status="UP" if s != "LCM" else "UP") for s in ("COMMON_SERVICES", "DOMAIN_MANAGER", "LCM", "OPERATIONS_MANAGER", "SDDC_MANAGER_UI")])
    dm = [dict(id=u("dom-m01"), name="ruh-m01", type="MANAGEMENT", status="ACTIVE", isManagementSsoDomain=True, ssoName="vsphere.local",
               vcenters=[dict(id=u("vc-m01"), fqdn=f"vcsa01.{D}")], clusters=[dict(id=u("cl-" + c)) for c in M01], nsxtCluster=dict(id=u("nsx-m01"), vipFqdn=f"ruh-nsxmgr.{D}", vip="10.20.10.10")),
          dict(id=u("dom-w01"), name="ruh-w01", type="VI", status="ACTIVE", isManagementSsoDomain=False, ssoName="vsphere.local",
               vcenters=[dict(id=u("vc-w01"), fqdn=f"vcsa-w01.{D}")], clusters=[dict(id=u("cl-" + c)) for c in W01], nsxtCluster=dict(id=u("nsx-w01"), vipFqdn=f"ruh-w01-nsx.{D}", vip="10.20.20.10"))]
    r["/v1/domains"] = dict(elements=dm)
    cls = []
    for c in M01 + W01:
        cls.append(dict(id=u("cl-" + c), name=c, primaryDatastoreName=f"{c.lower()}-vsan" if c in ("RUH-MGMT-01",) or c in W01 else f"{c.lower()}-vmfs-01",
                        primaryDatastoreType="VSAN" if c == "RUH-MGMT-01" or c in W01 else "VMFS_FC", isDefault=c in ("RUH-MGMT-01", "ruh-w01-cl01"), isStretched=False,
                        isImageBased=True, status="ACTIVE" if c != "ruh-w01-cl02" else "ERROR", hosts=[dict(id=u("h-" + h)) for h in HOSTS[c]]))
        vds = "DSwitch-RUH-Mgmt" if c in M01 else f"{c}-vds01"
        r[f"/v1/clusters/{u('cl-' + c)}/vdses"] = [dict(name=vds, mtu=9000, isUsedByNsxt=True, uplinks=["uplink1", "uplink2"],
                                                        nsxtSwitchConfig=dict(hostSwitchOperationalMode="STANDARD", transportZones=[dict(name="nsx-overlay-transportzone", transportType="OVERLAY")]),
                                                        niocBandwidthAllocations=[dict(type="vsan", niocTrafficResourceAllocation=dict(sharesInfo=dict(level="HIGH", shares=100))),
                                                                                  dict(type="vmotion", niocTrafficResourceAllocation=dict(sharesInfo=dict(level="LOW", shares=25))),
                                                                                  dict(type="virtualMachine", niocTrafficResourceAllocation=dict(sharesInfo=dict(level="HIGH", shares=100)))],
                                                        portGroups=[dict(name=f"{c.lower()}-pg-{t.lower()}", transportType=t, activeUplinks=["uplink1", "uplink2"], standbyUplinks=[], teamingPolicy="loadbalance_loadbased")
                                                                    for t in ("MANAGEMENT", "VMOTION", "VSAN", "VM_MANAGEMENT")])]
    r["/v1/clusters"] = dict(elements=cls)
    hosts = []
    for c, hl in HOSTS.items():
        for h in hl:
            m = c in M01
            hosts.append(dict(id=u("h-" + h), fqdn=h, esxiVersion="9.0.1.0-24957456", status="ASSIGNED", domain=dict(id=u("dom-m01" if m else "dom-w01")), cluster=dict(id=u("cl-" + c)),
                              ipAddresses=[dict(ipAddress=host_ip(h, 11), type="MANAGEMENT"), dict(ipAddress=host_ip(h, 12), type="VMOTION"), dict(ipAddress=host_ip(h, 13), type="VSAN")],
                              networkpool=dict(id=u("np-m01" if m else "np-w01"), name="ruh-m01-np" if m else "ruh-w01-np"),
                              hardwareVendor="Lenovo" if c == "RUH-MGMT-01" else "Dell Inc.", hardwareModel="ThinkSystem SR650 V3" if c == "RUH-MGMT-01" else "PowerEdge R750",
                              cpu=dict(cores=64, frequencyMHz=2100), memory=dict(totalCapacityMB=1048576), storage=dict(totalCapacityMB=15360000),
                              physicalNics=[dict(deviceName=f"vmnic{i}", macAddress=f"00:50:56:00:{i:02x}:01", speed=25000) for i in range(4)], compatibleStorageType="VSAN"))
    for i in (1, 2):
        hosts.append(dict(id=u(f"spare{i}"), fqdn=f"ruh-esx-spare0{i}.{D}", esxiVersion="9.0.1.0-24957456", status="UNASSIGNED_USEABLE", ipAddresses=[dict(ipAddress=f"10.20.11.{240 + i}", type="MANAGEMENT")],
                          networkpool=dict(name="ruh-w01-np"), hardwareVendor="Dell Inc.", hardwareModel="PowerEdge R750", cpu=dict(cores=64), memory=dict(totalCapacityMB=1048576)))
    r["/v1/hosts"] = dict(elements=hosts)
    r["/v1/network-pools"] = dict(elements=[dict(id=u("np-m01"), name="ruh-m01-np", networks=[dict(type="VMOTION", vlanId=1611, mtu=9000, subnet="10.20.12.0", mask="255.255.255.0", gateway="10.20.12.1", ipPools=[dict(start="10.20.12.100", end="10.20.12.200")]),
                                                                                             dict(type="VSAN", vlanId=1612, mtu=9000, subnet="10.20.13.0", mask="255.255.255.0", gateway="10.20.13.1", ipPools=[dict(start="10.20.13.100", end="10.20.13.200")])]),
                                            dict(id=u("np-w01"), name="ruh-w01-np", networks=[dict(type="VMOTION", vlanId=1621, mtu=9000, subnet="10.20.22.0", mask="255.255.255.0", gateway="10.20.22.1", ipPools=[dict(start="10.20.22.100", end="10.20.22.150")]),
                                                                                             dict(type="VSAN", vlanId=1622, mtu=9000, subnet="10.20.23.0", mask="255.255.255.0", gateway="10.20.23.1", ipPools=[dict(start="10.20.23.100", end="10.20.23.150")])])])
    r["/v1/vcenters"] = dict(elements=[dict(id=u("vc-m01"), fqdn=f"vcsa01.{D}", ipAddress="10.20.10.20", version="9.0.1.0-24957454", domain=dict(id=u("dom-m01"))),
                                       dict(id=u("vc-w01"), fqdn=f"vcsa-w01.{D}", ipAddress="10.20.20.20", version="9.0.1.0-24957454", domain=dict(id=u("dom-w01")))])
    r["/v1/nsxt-clusters"] = dict(elements=[dict(id=u("nsx-m01"), vipFqdn=f"ruh-nsxmgr.{D}", vip="10.20.10.10", version="9.0.1.0.24952110", status="ACTIVE", isShareable=True, domains=[dict(id=u("dom-m01"), name="ruh-m01")],
                                                 nodes=[dict(fqdn=f"ruh-nsxmgr0{i}.{D}", ipAddress=f"10.20.10.1{i}", name=f"ruh-nsxmgr0{i}") for i in (1, 2, 3)]),
                                            dict(id=u("nsx-w01"), vipFqdn=f"ruh-w01-nsx.{D}", vip="10.20.20.10", version="9.0.1.0.24952110", status="ACTIVE", isShareable=True, domains=[dict(id=u("dom-w01"), name="ruh-w01")],
                                                 nodes=[dict(fqdn=f"ruh-w01-nsx0{i}.{D}", ipAddress=f"10.20.20.1{i}", name=f"ruh-w01-nsx0{i}") for i in (1, 2, 3)])])
    r["/v1/edge-clusters"] = dict(elements=[dict(id=u("ec1"), name="RUH-EDGE-CL01", nsxtCluster=dict(id=u("nsx-m01")), edgeNodes=[dict(hostname=f"ruh-edge0{i}.{D}") for i in (1, 2)])])
    r["/v1/avns"] = [dict(name="ruh-xreg-seg01", regionType="X_REGION", subnet="10.20.80.0", subnetMask="255.255.255.0", gateway="10.20.80.1", mtu=8900, routerName="ruh-t1-mgmt", domainName=D),
                     dict(name="ruh-region-seg01", regionType="REGION_A", subnet="10.20.82.0", subnetMask="255.255.255.0", gateway="10.20.82.1", mtu=8900, routerName="ruh-t1-mgmt", domainName=D)]
    r["/v1/certificate-authorities"] = dict(elements=[dict(id="Microsoft", serverUrl=f"https://ca01.{D}/certsrv", username="svc-vcf-ca", templateName="VMware", secret="x")])
    r["/v1/releases"] = dict(elements=[dict(product="VCF", version=v, releaseDate=d_, minCompatibleVcfVersion="5.2.0.0", isApplicable=True,
                                            bom=[dict(name="VCENTER", version=v + "-1"), dict(name="NSX_T_MANAGER", version=v + ".2"), dict(name="HOST", version=v + "-3")])
                                       for v, d_ in (("9.0.1.0", "2025-09-30"), ("9.1.0.0", "2026-05-12"), ("9.1.2.0", "2026-10-20"))])
    r["/v1/personas"] = dict(elements=[dict(id=u("img1"), name="ruh-esx-9.0.1-dell", softwareInfo=dict(baseImage=dict(version="9.0.1.0.24957456"), addOn=dict(name="DEL-ESXi"), components=[dict(name="Dell-iSM")]))])
    r["/v1/users"] = dict(elements=[dict(name="administrator", domain="vsphere.local", type="USER", role=dict(name="ADMIN")),
                                    dict(name="viewer", domain="vsphere.local", type="USER", role=dict(name="VIEWER")),
                                    dict(name="vcf-ops", domain=D, type="GROUP", role=dict(name="OPERATOR"))])
    r["/v1/system/backup-configuration"] = dict(backupLocations=[dict(server=f"backup01.{D}", port=22, protocol="SFTP", directoryPath="/backups/sddc", username="sddcbackup", password="x")],
                                                backupSchedules=[dict(frequency="WEEKLY", daysOfWeek=["MONDAY", "THURSDAY"], hourOfTheDay=2, minuteOfTheHour=0, takeBackupOnStateChange=True, retentionPolicy=dict(numberOfMostRecentBackups=10))],
                                                encryption=dict(passphrase="x"))
    r["/v1/system/settings/depot"] = dict(vmwareAccount=dict(username="depot@corp.example", status="DEPOT_CONNECTION_SUCCESSFUL"), depotConfiguration=dict(isOfflineDepot=False))
    r["/v1/system/dns-configuration"] = dict(dnsServers=[dict(ipAddress="10.20.0.53", isPrimary=True), dict(ipAddress="10.20.0.54", isPrimary=False)])
    r["/v1/system/ntp-configuration"] = dict(ntpServers=[dict(ipAddress=f"ntp1.{D}"), dict(ipAddress=f"ntp2.{D}")])
    r["/v1/system/proxy-configuration"] = dict(isEnabled=False)
    for dmx, items in (("dom-m01", [(f"vcsa01.{D}", 640), (f"ruh-nsxmgr.{D}", 700), (f"ruh-sddc-manager.{D}", 380)]), ("dom-w01", [(f"vcsa-w01.{D}", 44), (f"ruh-w01-nsx.{D}", 25)])):
        r[f"/v1/domains/{u(dmx)}/resource-certificates"] = dict(elements=[dict(issuedTo=cn, issuedBy="CN=corp-ROOT-CA, DC=corp, DC=example", notBefore=iso(-400), notAfter=iso(days),
                                                                               numberOfDaysToExpire=days, expirationStatus="ACTIVE" if days > 30 else "EXPIRING") for cn, days in items])
    return r


def vcfa_world() -> dict:
    r: dict = {}
    r["/cloudapi/1.0.0/cells"] = [dict(name="vcfa01-cell-1", productVersion="9.0.1.0.24965121", isActive=True)]
    orgs = [dict(id=f"urn:vcloud:org:{u('org-' + n)}", name=n, displayName=dn, isEnabled=True, isClassicTenant=cl, isProviderConsumptionOrg=n == "System", canManageOrgs=n == "System",
                 creationStatus="READY", managedBy=dict(name="System", id="urn:vcloud:org:" + u("org-System")))
            for n, dn, cl in (("System", "System", False), ("Tenant-Cairo", "Cairo Holding", False), ("Tenant-Alex", "Alexandria Trading", False), ("Legacy-Apps", "Legacy Applications", True))]
    r["/cloudapi/1.0.0/orgs"] = orgs
    reg = dict(id=f"urn:vcloud:region:{u('reg1')}", name="ruh-region01", nsxManager=dict(name="ruh-nsxmgr", id=u("nsxm")), supervisors=[dict(name="sv-prod", id=u("sv1"))],
               storagePolicies=["vSAN Default Storage Policy", "ruh-gold"], status="READY", loadBalancerType="AVI", cpuCapacityMHz=1536000, cpuReservationCapacityMHz=1200000,
               memoryCapacityMiB=12582912, memoryReservationCapacityMiB=9437184, description="Riyadh region")
    r["/cloudapi/v1/regions"] = [reg]
    r["/cloudapi/v1/zones"] = [dict(id=f"urn:vcloud:zone:{u('z' + z)}", name=z, region=dict(name="ruh-region01", id=reg["id"]), supervisor=dict(name="sv-prod"), cpuCapacityMHz=768000, memoryCapacityMiB=6291456, status="READY")
                               for z in ("ruh-zone-a", "ruh-zone-b")]
    r["/cloudapi/v1/supervisors"] = [dict(name="sv-prod", supervisorId=u("sv1"), virtualCenter=dict(name=f"vcsa01.{D}", id=u("vc1")), region=dict(name="ruh-region01", id=reg["id"]),
                                          loadBalancerType="AVI", nsxManager=dict(name="ruh-nsxmgr", id=u("nsxm")), isDedicatedForClassicTenants=False)]
    quotas = []
    for org, cpu, mem in (("Tenant-Cairo", 200000, 1048576), ("Tenant-Alex", 100000, 524288)):
        o = next(x for x in orgs if x["name"] == org)
        quotas.append(dict(id=f"urn:vcloud:vdc:{u('q' + org)}", name=f"{org}-ruh", org=dict(name=org, id=o["id"]), region=dict(name="ruh-region01", id=reg["id"]), supervisors=[dict(name="sv-prod")],
                           zoneResourceAllocation=[dict(zone=dict(name=z), resourceAllocation=dict(cpuLimitMHz=cpu, cpuReservationMHz=cpu // 4, memoryLimitMiB=mem, memoryReservationMiB=mem // 4)) for z in ("ruh-zone-a", "ruh-zone-b")],
                           status="READY", isFullAllocation=False))
        r[f"/cloudapi/v1/virtualDatacenters/{quotas[-1]['id']}/namespaces"] = [dict(name=f"{org.split('-')[1].lower()}-{n}", project=dict(name="default-project"), zone=dict(name="ruh-zone-a"), status="READY") for n in ("web", "data")]
        r[f"/cloudapi/v1/virtualDatacenters/{quotas[-1]['id']}/virtualMachineClasses"] = [dict(name=n) for n in ("best-effort-small", "best-effort-medium", "guaranteed-large")]
    r["/cloudapi/v1/virtualDatacenters"] = quotas
    r["/cloudapi/v1/regionStoragePolicies"] = [dict(name=n, region=dict(name="ruh-region01"), storageCapacityMB=cap, storageConsumedMB=cap // 3, status="READY") for n, cap in (("vSAN Default Storage Policy", 40000000), ("ruh-gold", 20000000))]
    r["/cloudapi/v1/storageClasses"] = [dict(name=n, region=dict(name="ruh-region01"), storageCapacityMiB=cap, storageConsumedMiB=cap // 4, zones=[dict(name="ruh-zone-a"), dict(name="ruh-zone-b")]) for n, cap in (("vsan-default-storage-policy", 38000000), ("ruh-gold", 19000000))]
    r["/cloudapi/v1/virtualMachineClasses"] = [dict(name=n, region=dict(name="ruh-region01"), cpuCount=c, memoryMiB=m, reserved=g) for n, c, m, g in (("best-effort-small", 2, 4096, False), ("best-effort-medium", 4, 8192, False), ("guaranteed-large", 8, 32768, True))]
    r["/cloudapi/v1/providerGateways"] = [dict(id=f"urn:vcloud:providerGateway:{u('pg1')}", name="ruh-internet", status="REALIZED", orgRef=dict(name="System"), regionRef=dict(name="ruh-region01"), backingType="NSX_TIER0",
                                               backingRef=dict(name="ruh-t0-01"), ipSpaceRefs=[dict(name="ruh-public")], inboundRemoteNetworks=["0.0.0.0/0"], allowAdvertisingPrivateIpBlocks=False,
                                               natConfig=dict(enableSnat=True, ipSpaceRef=dict(name="ruh-public"), logging=False))]
    r["/cloudapi/v1/ipSpaces"] = [dict(id=f"urn:vcloud:ipSpace:{u('ips1')}", name="ruh-public", status="REALIZED", internalScopeCidrBlocks=[dict(cidr="203.0.113.0/24")], externalScopeCidr="0.0.0.0/0",
                                       ipAddressRanges=[dict(startIpAddress="203.0.113.10", endIpAddress="203.0.113.200")], regionRef=dict(name="ruh-region01"), defaultQuota=dict(maxIpCount=10, maxCidrCount=2, maxSubnetSize=28),
                                       subnetExclusive=False, providerVisibilityOnly=False, isImportedIpBlock=False),
                                  dict(id=f"urn:vcloud:ipSpace:{u('ips2')}", name="ruh-private-tgw", status="REALIZED", internalScopeCidrBlocks=[dict(cidr="10.240.0.0/16")], regionRef=dict(name="ruh-region01"),
                                       defaultQuota=dict(maxIpCount=-1, maxCidrCount=8, maxSubnetSize=24), subnetExclusive=True, providerVisibilityOnly=False)]
    r["/cloudapi/v1/edgeClusters"] = [dict(name="RUH-EDGE-CL01", regionRef=dict(name="ruh-region01"), nodeCount=2, deploymentType="ACTIVE_ACTIVE", healthStatus="UP")]
    r["/cloudapi/v1/contentLibraries"] = [dict(name="provider-os-images", org=dict(name="System"), libraryType="PROVIDER", isSubscribed=False, isShared=True, isProjectScoped=False, creationDate=iso(-200), status="READY",
                                               storageClasses=[dict(name="vsan-default-storage-policy", region=dict(name="ruh-region01"))]),
                                          dict(name="cairo-apps", org=dict(name="Tenant-Cairo"), libraryType="TENANT", isSubscribed=True, isShared=False, isProjectScoped=True, creationDate=iso(-60), status="READY",
                                               subscriptionConfig=dict(subscriptionUrl="https://images.corp.example/lib.json", password="x"), storageClasses=[dict(name="ruh-gold", region=dict(name="ruh-region01"))])]
    r["/cloudapi/1.0.0/virtualCenters"] = [dict(name=f"vcsa01.{D}", url=f"https://vcsa01.{D}", vcVersion="9.0.1", isEnabled=True, isConnected=True, status="READY", mode="CLOUD")]
    r["/cloudapi/v1/nsxManagers"] = [dict(name="ruh-nsxmgr", url=f"https://ruh-nsxmgr.{D}", version="9.0.1.0", status="REALIZED")]
    r["/cloudapi/v1/orgSettings/ldap"] = [dict(org=dict(name="Tenant-Alex", id=next(x["id"] for x in orgs if x["name"] == "Tenant-Alex")), ldapMode="CUSTOM", customOrgLdapSettings=dict(hostName=f"dc01.{D}", searchBase="DC=alex,DC=corp,DC=example"))]
    for o in orgs:
        oid = o["id"].rsplit(":", 1)[1]
        r[f"/api/admin/org/{oid}/settings/oauth"] = dict(enabled=o["name"] == "Tenant-Cairo", providerName="Cairo IdP", issuerId=f"https://idp.cairo.{D}") if o["name"] != "Legacy-Apps" else dict(enabled=False)
    return r


def avi_world() -> dict:
    r: dict = {}
    base = "https://avi-ctrl.corp.example/api"
    ref = lambda kind, name: f"{base}/{kind}/{kind}-{u(name)[:8]}#{name}"  # noqa: E731
    r["/api/initial-data"] = dict(version=dict(Version="31.1.1", build="9122"))
    r["/api/cluster"] = dict(name="avi-ctrl-cluster", virtual_ip=dict(addr="10.20.81.10", type="V4"), nodes=[dict(name=f"avi-ctrl0{i}", ip=dict(addr=f"10.20.81.1{i}", type="V4")) for i in (1, 2, 3)])
    r["/api/cluster/runtime"] = dict(cluster_state=dict(state="CLUSTER_UP_HA_ACTIVE"), node_states=[dict(name=f"avi-ctrl0{i}", role="CLUSTER_LEADER" if i == 1 else "CLUSTER_FOLLOWER", state="CLUSTER_ACTIVE", up_since=iso(-30)) for i in (1, 2, 3)])
    r["/api/systemconfiguration"] = dict(dns_configuration=dict(server_list=[dict(addr="10.20.0.53"), dict(addr="10.20.0.54")], search_domain=D), ntp_configuration=dict(ntp_servers=[dict(server=dict(addr=f"ntp1.{D}"))]), default_license_tier="ENTERPRISE")
    r["/api/licensing"] = dict(license_tier="ENTERPRISE", licenses=[dict(license_name="Avi for VCF", license_id="lic-1", tier_type="ENTERPRISE", cores=64, expiry_at="2027-12-31T00:00:00", license_string="AAAAA-BBBBB-CCCCC-DDDDD-99999")])
    r["/api/cloud"] = [dict(uuid="cloud-1", name="ruh-nsx-cloud", vtype="CLOUD_NSXT", dhcp_enabled=False, license_tier="ENTERPRISE", license_type="LIC_CORES", ipam_provider_ref=ref("ipamdnsproviderprofile", "ruh-ipam"),
                            dns_provider_ref=ref("ipamdnsproviderprofile", "ruh-dns"), tenant_ref=ref("tenant", "admin"),
                            nsxt_configuration=dict(nsxt_url=f"ruh-nsxmgr.{D}", management_network_config=dict(transport_zone="/infra/sites/default/enforcement-points/default/transport-zones/tz-overlay", tz_type="OVERLAY",
                                                                                                         overlay_segment=dict(segment_id="/infra/segments/ruh-avi-mgmt")),
                                                    data_network_config=dict(transport_zone="/infra/sites/default/enforcement-points/default/transport-zones/tz-overlay", tier1_segment_config=dict(manual=dict(tier1_lrs=[dict(tier1_lr_id="/infra/tier-1s/ruh-t1-avi")])))))]
    r["/api/serviceenginegroup"] = [dict(uuid="seg-1", name="Default-Group", cloud_ref=ref("cloud", "ruh-nsx-cloud"), tenant_ref=ref("tenant", "admin"), ha_mode="HA_MODE_SHARED_PAIR", algo="PLACEMENT_ALGO_PACKED", active_standby=True,
                                         min_se=2, max_se=4, buffer_se=1, max_vs_per_se=10, vcpus_per_se=2, memory_per_se=4096, disk_per_se=25, se_name_prefix="ruh", vcenter_folder="AviSeFolder", license_tier="ENTERPRISE"),
                                    dict(uuid="seg-2", name="ruh-seg-prod", cloud_ref=ref("cloud", "ruh-nsx-cloud"), tenant_ref=ref("tenant", "admin"), ha_mode="HA_MODE_SHARED", algo="PLACEMENT_ALGO_DISTRIBUTED", active_standby=False,
                                         min_se=2, max_se=10, buffer_se=1, max_vs_per_se=20, vcpus_per_se=4, memory_per_se=8192, disk_per_se=40, se_name_prefix="ruhprod", vcenter_folder="AviSeFolder")]
    r["/api/serviceengine-inventory"] = [dict(config=dict(uuid=f"se-{i}", name=f"ruh-se-0{i}", se_group_ref=ref("serviceenginegroup", "Default-Group" if i <= 2 else "ruh-seg-prod"), cloud_ref=ref("cloud", "ruh-nsx-cloud"),
                                                          mgmt_vnic=dict(vnic_networks=[dict(ip=dict(ip_addr=dict(addr=f"10.20.81.{30 + i}")))]), data_vnics=[dict(vnic_networks=[dict(ip=dict(ip_addr=dict(addr=f"10.30.5.{10 + i}")))])]),
                                              runtime=dict(oper_status=dict(state="OPER_UP" if i != 4 else "OPER_DOWN", reason=[] if i != 4 else ["SE heartbeat lost"]), version="31.1.1", power_state="OPER_UP"),
                                              health_score=dict(health_score=95 if i != 4 else 0)) for i in range(1, 5)]
    vss = []
    vsvips = []
    pools = []
    for i, (name, port, ssl_, state) in enumerate((("vcfa-portal", 443, True, "OPER_UP"), ("ops-logs-vip", 443, True, "OPER_UP"), ("cairo-web", 443, True, "OPER_UP"), ("alex-api", 8443, True, "OPER_DOWN"), ("legacy-app", 80, False, "OPER_UP"))):
        vsvips.append(dict(uuid=f"vsvip-{u(name)[:8]}", name=f"{name}-vip", vip=[dict(vip_id="0", ip_address=dict(addr=f"10.30.10.{10 + i}"))], dns_info=[dict(fqdn=f"{name}.{D}")]))
        pools.append(dict(config=dict(uuid=f"pool-{i}", name=f"{name}-pool", tenant_ref=ref("tenant", "admin"), cloud_ref=ref("cloud", "ruh-nsx-cloud"), lb_algorithm="LB_ALGORITHM_LEAST_CONNECTIONS", default_server_port=port,
                                      servers=[dict(ip=dict(addr=f"10.30.20.{10 * i + k}"), port=port, enabled=True) for k in range(1, 4)], health_monitor_refs=[ref("healthmonitor", "System-HTTPS" if ssl_ else "System-HTTP")],
                                      tier1_lr="/infra/tier-1s/ruh-t1-avi"),
                          runtime=dict(oper_status=dict(state=state))))
        vss.append(dict(config=dict(uuid=f"vs-{i}", name=name, tenant_ref=ref("tenant", "admin"), cloud_ref=ref("cloud", "ruh-nsx-cloud"), se_group_ref=ref("serviceenginegroup", "Default-Group" if i < 3 else "ruh-seg-prod"),
                                    vsvip_ref=f"{base}/vsvip/{vsvips[-1]['uuid']}#{vsvips[-1]['name']}", pool_ref=ref("pool", f"{name}-pool"), application_profile_ref=ref("applicationprofile", "System-Secure-HTTP" if ssl_ else "System-HTTP"),
                                    ssl_key_and_certificate_refs=[ref("sslkeyandcertificate", f"{name}-cert")] if ssl_ else [], services=[dict(port=port, enable_ssl=ssl_)], type="VS_TYPE_NORMAL", enabled=True, traffic_enabled=True),
                        runtime=dict(oper_status=dict(state=state, reason=["Pool down"] if state != "OPER_UP" else [])), health_score=dict(health_score=90 if state == "OPER_UP" else 0)))
    r["/api/virtualservice-inventory"] = vss
    r["/api/vsvip"] = vsvips
    r["/api/pool-inventory"] = pools
    r["/api/network"] = [dict(name="ruh-avi-data", cloud_ref=ref("cloud", "ruh-nsx-cloud"), dhcp_enabled=False, vrf_context_ref=ref("vrfcontext", "ruh-t1-avi"),
                              configured_subnets=[dict(prefix=dict(ip_addr=dict(addr="10.30.10.0"), mask=24), static_ip_ranges=[dict(range=dict(begin=dict(addr="10.30.10.10"), end=dict(addr="10.30.10.99")), type="STATIC_IPS_FOR_VIP")])]),
                         dict(name="ruh-avi-mgmt", cloud_ref=ref("cloud", "ruh-nsx-cloud"), dhcp_enabled=False, configured_subnets=[dict(prefix=dict(ip_addr=dict(addr="10.20.81.0"), mask=24), static_ip_ranges=[dict(range=dict(begin=dict(addr="10.20.81.30"), end=dict(addr="10.20.81.60")), type="STATIC_IPS_FOR_SE")])])]
    r["/api/ipamdnsproviderprofile"] = [dict(name="ruh-ipam", type="IPAMDNS_TYPE_INTERNAL", internal_profile=dict(usable_networks=[dict(nw_ref=ref("network", "ruh-avi-data"))])),
                                        dict(name="ruh-dns", type="IPAMDNS_TYPE_INTERNAL_DNS", internal_profile=dict(dns_service_domain=[dict(domain_name=D)]))]
    certs = []
    for name, days in (("vcfa-portal-cert", 400), ("ops-logs-vip-cert", 300), ("cairo-web-cert", 18), ("alex-api-cert", -5), ("System-Default-Cert", 3000)):
        certs.append(dict(name=name, type="SSL_CERTIFICATE_TYPE_VIRTUALSERVICE" if not name.startswith("System") else "SSL_CERTIFICATE_TYPE_SYSTEM", key="-----BEGIN PRIVATE KEY-----", key_passphrase="x",
                          certificate=dict(certificate=make_cert(name.replace("-cert", "") + "." + D, days), self_signed=name.startswith("System"),
                                           expiry_status="SSL_CERTIFICATE_GOOD" if days > 30 else ("SSL_CERTIFICATE_EXPIRY_WARNING" if days > 0 else "SSL_CERTIFICATE_EXPIRED"))))
    r["/api/sslkeyandcertificate"] = certs
    r["/api/vrfcontext"] = [dict(name="global", cloud_ref=ref("cloud", "ruh-nsx-cloud")), dict(name="ruh-t1-avi", cloud_ref=ref("cloud", "ruh-nsx-cloud"), static_routes=[dict(prefix=dict(ip_addr=dict(addr="0.0.0.0"), mask=0), next_hop=dict(addr="10.30.10.1"))])]
    r["/api/backupconfiguration"] = [dict(name="Backup-Configuration", remote_hostname=f"backup01.{D}", remote_directory="/backups/avi", upload_to_remote_host=True, maximum_backups_stored=4, backup_passphrase="x", ssh_user_ref=ref("cloudconnectoruser", "backup"))]
    r["/api/scheduler"] = [dict(name="Default-Scheduler", enabled=True, frequency=1, frequency_unit="SCHEDULER_FREQUENCY_UNIT_DAY", run_mode="RUN_MODE_PERIODIC", backup_config_ref=ref("backupconfiguration", "Backup-Configuration"))]
    r["/api/tenant"] = [dict(name="admin"), dict(name="tenant-cairo")]
    r["/api/authprofile"] = [dict(name="corp-ldap", type="AUTH_PROFILE_LDAP", ldap=dict(server=[f"dc01.{D}"], base_dn="DC=corp,DC=example", bind_password="x"))]
    return r


def recovery_world() -> dict:
    r: dict = {}
    srm = "/api/rest/srm/v2"
    vr = "/api/rest/vr/v2"
    pid = u("pair-ruh-jed")
    lsrm, rsrm = u("srm-ruh"), u("srm-jed")
    srv = lambda name, ver, sid: dict(id=sid, url=f"https://{name}:443", name=name, server_status="OK", version=ver, build_number="24963000", certificates=[])  # noqa: E731
    r[f"{srm}/server/info"] = dict(**srv(f"dr-ruh.{D}", "9.0.1.0", lsrm), vc_guid=u("vc-m01"), vc_name=f"vcsa01.{D}", extension_key="com.vmware.vcDr")
    r[f"{srm}/pairings"] = [dict(pairing_id=pid, local_vc_server=srv(f"vcsa01.{D}", "9.0.1", u("vc-m01")), remote_vc_server=srv(f"jed-vcsa-m01.{D}", "9.1.0", u("vc-jed")),
                                 local_srm_server=srv(f"dr-ruh.{D}", "9.0.1.0", lsrm), remote_srm_server=srv(f"dr-jed.{D}", "9.0.1.0", rsrm))]
    groups = [dict(id=f"pg-{n}", name=n, protected_site_name="ruh", recovery_site_name="jed", total_vms=v, replication_type=t, status=s, recovery_status="READY", location_name="Protection Groups", description="")
              for n, v, t, s in (("pg-erp", 6, "vr", "OK"), ("pg-web", 12, "vr", "OK"), ("pg-db-array", 4, "abr", "WARNING"))]
    r[f"{srm}/pairings/{pid}/protection-management/groups"] = groups
    for g in groups:
        r[f"{srm}/pairings/{pid}/protection-management/groups/{g['id']}/vms"] = [dict(id=f"vm-{g['name']}-{k}", name=f"{g['name'][3:]}-vm{k:02d}", protection_status="OK") for k in range(1, g["total_vms"] + 1)]
    plans = [dict(id="rp-1", name="RP-ERP", status="READY", protected_site_name="ruh", recovery_site_name="jed", is_running=False, plan_rwr_enabled=False, location_name="Recovery Plans"),
             dict(id="rp-2", name="RP-Full-Site", status="READY", protected_site_name="ruh", recovery_site_name="jed", is_running=False, plan_rwr_enabled=True, location_name="Recovery Plans")]
    r[f"{srm}/pairings/{pid}/recovery-management/plans"] = plans
    r[f"{srm}/pairings/{pid}/recovery-management/plans/rp-1/protection-groups"] = [dict(id="pg-pg-erp", name="pg-erp")]
    r[f"{srm}/pairings/{pid}/recovery-management/plans/rp-2/protection-groups"] = [dict(id=g["id"], name=g["name"]) for g in groups]
    for s, site in ((lsrm, "ruh"), (rsrm, "jed")):
        b = f"{srm}/pairings/{pid}/srms/{s}/inventory-mappings"
        o = "jed" if site == "ruh" else "ruh"
        r[f"{b}/folders"] = [dict(id="m1", protected_folder=dict(name=f"{site.upper()}-VMs"), recovery_folder=dict(name=f"{o.upper()}-VMs-DR"))]
        r[f"{b}/networks"] = [dict(id="m2", protected_network=dict(name=f"{site}-pg-app"), recovery_network=dict(name=f"{o}-pg-app"))]
        r[f"{b}/resources"] = [dict(id="m3", protected_resource=dict(name=f"{site.upper()}-PROD-01"), recovery_resource=dict(name=f"{o.upper()}-PROD-01"))]
        r[f"{b}/storage-policies"] = [dict(id="m4", protected_storage_policy=dict(name="vSAN Default Storage Policy"), recovery_storage_policy=dict(name="vSAN Default Storage Policy"))]
        r[f"{b}/test-networks"] = []
        r[f"{b}/placeholder-datastores"] = [dict(id="ph1", name=f"{site}-placeholder-ds")]
        r[f"{srm}/pairings/{pid}/srms/{s}/replication-management/abr/array-managers"] = [dict(id="am1", name=f"{site}-powermax", storage_adapter=dict(name="Dell PowerMax SRA"), status="OK")] if site == "ruh" else []
    vpid = u("vr-pair")
    r[f"{vr}/pairings"] = [dict(pairing_id=vpid, local_vrms=dict(name=f"dr-ruh.{D}", version="9.0.1.0", server_status="OK"), remote_vrms=dict(name=f"dr-jed.{D}", version="9.0.1.0", server_status="OK"),
                                local_vc_server=dict(name=f"vcsa01.{D}"), remote_vc_server=dict(name=f"jed-vcsa-m01.{D}"))]
    reps = []
    for g in groups[:2]:
        for k in range(1, g["total_vms"] + 1):
            viol = g["name"] == "pg-web" and k == 3
            reps.append(dict(id=f"rep-{g['name']}-{k}", name=f"{g['name'][3:]}-vm{k:02d}", source_site_name="ruh", target_site_name="jed", rpo=15 if g["name"] == "pg-erp" else 60,
                             status=dict(status="OK" if not viol else "RPO_VIOLATION", rpo_violation=viol), type="OUTGOING", enhanced_replication=True, mpit_enabled=g["name"] == "pg-erp", mpit_instances=6 if g["name"] == "pg-erp" else 0,
                             mpit_days=1, quiescing_enabled=False, network_compression_enabled=True, encryption_enabled=True, last_sync_time=iso(-0.01), last_sync_duration=42, last_sync_size=104857600,
                             replication_server_name="dr-jed-vr01", recovery_solution="SRM", current_rpo_violation=60 if viol else 0))
    r[f"{vr}/pairings/{vpid}/replications"] = reps
    return r


def logs_world() -> dict:
    r: dict = {}
    r["/api/v2/version"] = dict(releaseName="GA", version="9.0.1-24960350")
    r["/api/v2/cluster/vips"] = dict(vips=[dict(ipAddress="10.20.10.40", fqdn=f"ops-logs.{D}")])
    r["/api/v2/time/config"] = dict(ntpConfig=dict(timeReference="NTP_SERVER", ntpServers=[f"ntp1.{D}", f"ntp2.{D}"]))
    r["/api/v2/auth-providers"] = dict(providers=["Local", "ActiveDirectory"])
    r["/api/v2/vsphere"] = dict(vCenterServers=[dict(hostname=f"vcsa01.{D}", username="svc-logs@vsphere.local", syslogProtocol="tcp", esxiHostsConfigured=True, configureNewEsxiHostsAutomatically=True, passwordSet=True,
                                                     vsphereEventsEnabled=True, target=f"ops-logs.{D}", collectionStatus="Collecting", uuid=u("lv1"), userTags=""),
                                                dict(hostname=f"vcsa-w01.{D}", username="svc-logs@vsphere.local", syslogProtocol="tcp", esxiHostsConfigured=False, configureNewEsxiHostsAutomatically=False, passwordSet=True,
                                                     vsphereEventsEnabled=True, target=f"ops-logs.{D}", collectionStatus="Error", collectionStatusDetails="vCenter Server SSL Certificate is not trusted", uuid=u("lv2"), userTags="")])
    r["/api/v2/vrops"] = dict(hostname=f"vcf-ops01.{D}", username="admin", alertsIntegration=True, launchInContext=True)
    r["/api/v2/licenses"] = dict(entitlementType="VCF", licenses=[dict(id=u("lic"), status="Active", error="", configuration="VCF entitlement", licenseKey="AAAAA-BBBBB-CCCCC-DDDDD-77777", infinite=True, count=0, typeEnum="VCF", expirationDate=0)],
                                 entitlement=dict(isEvaluationPeriod=False))
    r["/api/v2/ceip"] = dict(feedback=True)
    r["/api/v2/ad/config"] = dict(enableAD=True, domain=D, connectionType="LDAPS")
    r["/api/v2/log-forwarder"] = [dict(id=u("fw1"), name="siem-qradar", host=f"siem01.{D}", port=514, protocol="syslog", sslEnabled=True, workerCount=8, filter="", tags={"site": "ruh"},
                                       forwarderStats=dict(state="ACTIVE", rate=1200, logsForwarded=98000000, logsDropped=1520))]
    r["/api/v1/content/contentpack/list"] = dict(contentPackMetadataList=[dict(name=n, namespace=ns, contentVersion=v, author="VMware") for n, ns, v in (("VMware - vSphere", "com.vmware.vsphere", "9.0"), ("VMware - NSX", "com.vmware.nsxt", "9.0"), ("VMware - VCF", "com.vmware.vcf", "9.0"))])
    r["/api/v1/agent/groups"] = dict(groups=[dict(name="Linux servers", criteria="os=linux")])
    r["/api/v2/user-groups"] = dict(userGroups=[dict(name="vcf-admins", provider="ActiveDirectory", domain=D, roles=["Super Admin"])])
    return r


WORLDS = {"nsx": nsx_world, "sddcm": sddcm_world, "vcfa": vcfa_world, "avi": avi_world, "recovery": recovery_world, "logs": logs_world}

# ---------------------------------------------------------------- server


class Handler(BaseHTTPRequestHandler):
    product = ""
    routes: dict = {}
    deny: list = []
    page = 50
    calls: list = []

    def log_message(self, fmt, *args):  # quiet
        pass

    def send(self, code: int, body=None, headers=None, raw: bytes | None = None):
        data = raw if raw is not None else (b"" if body is None else json.dumps(body).encode())
        self.send_response(code)
        self.send_header("Content-Type", "application/json" if raw is None else "application/xml")
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def body(self) -> bytes:
        n = int(self.headers.get("Content-Length") or 0)
        return self.rfile.read(n) if n else b""

    def basic_user(self) -> str:
        a = self.headers.get("Authorization", "")
        if a.startswith("Basic "):
            return base64.b64decode(a[6:]).decode().split(":", 1)[0]
        return ""

    # -- sign-in per product
    def login(self, path: str) -> bool:
        p, b = self.product, self.body()
        if p == "nsx" and path == "/api/session/create":
            user = parse_qs(b.decode()).get("j_username", [""])[0]
            if user == "wrong":
                return self.send(403, {"error_message": "Not authorized"}) or True
            return self.send(200, None, {"X-XSRF-TOKEN": "xsrf-1", "Set-Cookie": "JSESSIONID=abc; Path=/"}) or True
        if p == "sddcm" and path == "/v1/tokens":
            if json.loads(b or b"{}").get("username") == "wrong":
                return self.send(401, {"message": "Bad credentials"}) or True
            return self.send(200, {"accessToken": "sddc-token", "refreshToken": {"id": "r1"}}) or True
        if p == "vcfa" and path == "/api/versions":
            xml = '<SupportedVersions><VersionInfo deprecated="false"><Version>40.0</Version></VersionInfo><VersionInfo deprecated="false"><Version>9.0.0</Version></VersionInfo>' \
                  '<VersionInfo deprecated="false"><Version>10.0.0.0-alpha</Version></VersionInfo></SupportedVersions>'
            return self.send(200, raw=xml.encode()) or True
        if p == "vcfa" and path == "/cloudapi/1.0.0/sessions/provider":
            if self.basic_user().startswith("wrong"):
                return self.send(401, {"message": "bad"}) or True
            return self.send(200, {"org": {"name": "System"}, "roles": ["System Administrator"]}, {"X-VMWARE-VCLOUD-ACCESS-TOKEN": "vcfa-token"}) or True
        if p == "avi" and path == "/login":
            if json.loads(b or b"{}").get("username") == "wrong":
                return self.send(401, {"error": "Invalid credentials"}) or True
            return self.send(200, {"version": {"Version": "31.1.1", "build": 9122}, "user": {"username": "svc-veat"}}, {"Set-Cookie": "csrftoken=csrf-1; Path=/"}) or True
        if p == "recovery" and re.fullmatch(r"/api/rest/(srm|vr)/v2/session", path) and self.command == "POST":
            if self.basic_user() == "wrong":
                return self.send(401, {"message": "bad"}) or True
            return self.send(200, {"session_id": "srm-session" if "/srm/" in path else "vr-session"}) or True
        if p == "recovery" and path.endswith("/remote-session"):
            return self.send(200 if self.basic_user() else 401, {"session_id": "remote"}) or True
        if p == "logs" and path == "/api/v2/sessions":
            if json.loads(b or b"{}").get("username") == "wrong":
                return self.send(401, {"errorMessage": "Invalid username or password"}) or True
            return self.send(200, {"userId": u("logs-user"), "sessionId": "logs-session", "ttl": 1800}) or True
        return False

    def authorized(self) -> bool:
        h = self.headers
        p = self.product
        if p == "nsx":
            return h.get("X-XSRF-TOKEN") == "xsrf-1" or bool(self.basic_user())
        if p == "sddcm":
            return h.get("Authorization") == "Bearer sddc-token"
        if p == "vcfa":
            return h.get("Authorization") == "Bearer vcfa-token" and "version=9.0.0" in h.get("Accept", "")
        if p == "avi":
            return h.get("X-Avi-Tenant") == "*" and bool(h.get("X-Avi-Version"))
        if p == "recovery":
            return h.get("x-dr-session") in ("srm-session", "vr-session")
        if p == "logs":
            return h.get("Authorization") == "Bearer logs-session"
        return False

    def page_out(self, items: list, q: dict):
        p = self.product
        if p == "nsx":
            start = int(q.get("cursor", ["0"])[0] or 0)
            chunk = items[start:start + self.page]
            out = {"results": chunk, "result_count": len(items)}
            if start + self.page < len(items):
                out["cursor"] = str(start + self.page)
            return out
        if p == "vcfa":
            ps = int(q.get("pageSize", ["25"])[0])
            pg = int(q.get("page", ["1"])[0])
            pages = max(1, -(-len(items) // ps))
            return {"resultTotal": len(items), "pageCount": pages, "page": pg, "pageSize": ps, "values": items[(pg - 1) * ps: pg * ps]}
        if p == "avi":
            ps = min(int(q.get("page_size", ["25"])[0]), 3)  # small pages so `next` is followed
            pg = int(q.get("page", ["1"])[0])
            out = {"count": len(items), "results": items[(pg - 1) * ps: pg * ps]}
            if pg * ps < len(items):
                path = urlparse(self.path).path
                out["next"] = f"https://avi-ctrl.corp.example{path}?page={pg + 1}&page_size={ps}"
            return out
        if p == "recovery":
            lim = min(int(q.get("limit", ["100"])[0]), 5)
            off = int(q.get("offset", ["0"])[0])
            return {"list": items[off:off + lim], "_meta": {"total": len(items), "offset": off, "limit": lim}}
        return items

    def handle_any(self):
        url = urlparse(self.path)
        path, q = url.path.rstrip("/") or "/", parse_qs(url.query)
        Handler.calls.append(f"{self.command} {self.path}")
        if self.login(path):
            return
        if self.command in ("DELETE",) or path in ("/api/session/destroy", "/logout"):
            return self.send(200, {})
        if not self.authorized():
            return self.send(401, {"message": "not authenticated"})
        if any(path.startswith(d) for d in self.deny):
            return self.send(403, {"message": "Permission denied"})
        if self.command != "GET":
            return self.send(405, {"message": "read only mock"})
        if path not in self.routes:
            return self.send(404, {"message": f"no such path {path}"})
        v = self.routes[path]
        if self.product == "nsx" and path == "/api/v1/transport-nodes" and q.get("node_types") != ["EdgeNode"]:
            v = []
        if self.product == "nsx" and path == "/api/v1/alarms" and q.get("status") != ["OPEN"]:
            v = []
        if isinstance(v, list):
            v = self.page_out(v, q)
        self.send(200, v)

    do_GET = do_POST = do_DELETE = do_PUT = handle_any


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--product", choices=sorted(WORLDS), required=True)
    ap.add_argument("--port", type=int, default=9443)
    ap.add_argument("--deny", action="append", default=[], help="answer 403 for paths starting with this")
    ap.add_argument("--page", type=int, default=50, help="NSX page size (cursor paging)")
    ap.add_argument("--dump", action="store_true", help="print the routes as JSON and exit")
    a = ap.parse_args()
    routes = WORLDS[a.product]()
    if a.dump:
        print(json.dumps(routes, indent=1, default=str))
        return
    Handler.product, Handler.routes, Handler.deny, Handler.page = a.product, routes, a.deny, a.page
    d = tempfile.mkdtemp()
    crt, key = os.path.join(d, "c.pem"), os.path.join(d, "k.pem")
    os.system(f"openssl req -x509 -newkey rsa:2048 -nodes -keyout {key} -out {crt} -days 2 -subj /CN=localhost >/dev/null 2>&1")
    srv = ThreadingHTTPServer(("127.0.0.1", a.port), Handler)
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(crt, key)
    srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
    print(f"mock {a.product} on https://127.0.0.1:{a.port}", flush=True)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        sys.exit(0)


if __name__ == "__main__":
    main()
