import Foundation
import StoreKit

private let annual = "dev.facesentinel.desktop.pro.annual"

private func eligible(_ transaction: Transaction) -> Bool {
    transaction.productID == annual && transaction.productType == .autoRenewable
        && transaction.revocationDate == nil && !transaction.isUpgraded
}

private func entitled() async -> Bool {
    // StoreKit includes subscribers in billing grace period.
    for await result in Transaction.currentEntitlements {
        if case .verified(let transaction) = result, eligible(transaction) {
            return true
        }
    }
    return false
}

@_cdecl("idar_listen")
public func listen() {
    Task {
        for await result in Transaction.updates {
            if case .verified(let transaction) = result, transaction.productID == annual {
                // Access is always derived from StoreKit, never a local unlock flag.
                await transaction.finish()
            }
        }
    }
}

@MainActor
private func perform(_ action: String) async throws -> String {
    switch action {
    case "access": return await entitled() ? "active" : "inactive"
    case "restore":
        try await AppStore.sync()
        return await entitled() ? "active" : "inactive"
    case "price", "purchase":
        guard let product = try await Product.products(for: [annual]).first,
              product.id == annual, product.type == .autoRenewable,
              let period = product.subscription?.subscriptionPeriod,
              period.unit == .year, period.value == 1 else { return "unavailable" }
        if action == "price" { return product.displayPrice }
        if await entitled() { return "active" }
        switch try await product.purchase() {
        case .success(.verified(let transaction)) where eligible(transaction):
            guard await entitled() else { return "unavailable" }
            await transaction.finish()
            return "active"
        case .pending: return "pending"
        case .userCancelled: return "cancelled"
        default: return "unavailable"
        }
    default: return "unavailable"
    }
}

@_cdecl("idar_store")
public func store(_ input: UnsafePointer<CChar>, _ context: UInt,
                  _ reply: @escaping @convention(c) (UInt, UnsafePointer<CChar>) -> Void) {
    let action = String(cString: input)
    Task { @MainActor in
        let result = (try? await perform(action)) ?? "unavailable"
        result.withCString { reply(context, $0) }
    }
}
