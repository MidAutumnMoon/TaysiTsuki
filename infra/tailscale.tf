provider "tailscale" {
  oauth_client_id     = local.secrets.tailscale.oauth_id
  oauth_client_secret = local.secrets.tailscale.oauth_secret
  tailnet             = local.tailnet
}

data "tailscale_devices" "all" {}

locals {
  # hostname -> device id, used for tagging and route approval
  __device_id = {
    for dev in data.tailscale_devices.all.devices :
    dev.hostname => dev.id
  }
}

resource "tailscale_acl" "main" {
  acl = jsonencode({
    # tagging devices through the API only works for tags that
    # have owners declared here
    tagOwners : {
      "tag:phone"  = ["autogroup:admin"]
      "tag:server" = ["autogroup:admin"]
    }
    acls : [
      # phone: umi's LAN services and tagged servers
      {
        action = "accept"
        users  = ["tag:phone"]
        ports = [
          "10.0.1.0/24:*",
          "fda1:ac04:d4f6::/64:*",
          "tag:server:*",
        ]
      },
      # servers reach each other and the LAN subnet (uk-01's
      # split-dns path to 10.0.1.30:53)
      {
        action = "accept"
        users  = ["tag:server"]
        ports = [
          "10.0.1.0/24:*",
          "fda1:ac04:d4f6::/64:*",
          "tag:server:*",
        ]
      },
    ]
  })
}

resource "tailscale_dns_configuration" "main" {
  magic_dns          = true
  override_local_dns = false

  split_dns {
    domain = local.im_418
    nameservers {
      address            = "10.0.1.30"
      use_with_exit_node = false
    }
  }
}

resource "tailscale_device_tags" "umi" {
  device_id = local.__device_id["umi"]
  tags      = ["tag:server"]
}

resource "tailscale_device_tags" "uk-01" {
  device_id = local.__device_id["uk-01"]
  tags      = ["tag:server"]
}

# `routes` is authoritative: every route enabled for the device must
# be listed or the apply disables it. Subnet route approval requires
# the nix advertisement active first (machine/umi/module.nix).
resource "tailscale_device_subnet_routes" "umi" {
  device_id = local.__device_id["umi"]
  routes    = ["10.0.1.0/24", "fda1:ac04:d4f6::/64"]
}
