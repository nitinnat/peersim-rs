//! Components ported in wave 3 that are not graph wiring, reports or the vector package:
//! `example.loadbalance`, `OscillatingNetwork`, the end-to-end transport family (in
//! `transport.rs`) and the classes that cannot be constructed from a configuration.

mod loadbalance;
mod no_constructor;
mod oscillating;

use super::transport;
use crate::registry::Registry;
use crate::sim::SimRng;

pub fn register<R: SimRng>(r: &mut Registry<R>) {
    no_constructor::register(r);

    r.control("peersim.dynamics.OscillatingNetwork", |p, s| {
        Ok(Box::new(oscillating::OscillatingNetwork::new(p, s)?))
    });

    r.protocol("example.loadbalance.BasicBalance", |p, s| {
        Ok(Box::new(loadbalance::BasicBalance::new(p, s)?))
    });
    r.protocol("example.loadbalance.AvgBalance", |p, s| {
        Ok(Box::new(loadbalance::BasicBalance::new_avg(p, s)?))
    });
    r.control("example.loadbalance.LBObserver", |p, s| {
        Ok(Box::new(loadbalance::LBObserver::new(p, s)?))
    });
    r.control("example.loadbalance.QuotaObserver", |p, s| {
        Ok(Box::new(loadbalance::QuotaObserver::new(p, s)?))
    });
    r.control("example.loadbalance.ResetQuota", |p, s| {
        Ok(Box::new(loadbalance::ResetQuota::new(p, s)?))
    });
    r.control("example.loadbalance.LinearDistributionInitializer", |p, s| {
        Ok(Box::new(loadbalance::LinearDistributionInitializer::new(p, s)?))
    });

    r.protocol("peersim.transport.E2ETransport", |p, s| {
        Ok(Box::new(transport::E2ETransport::new(p, s)?))
    });
    r.control("peersim.transport.UniformRouterAssignment", |p, s| {
        Ok(Box::new(transport::UniformRouterAssignment::new(p, s)?))
    });
    r.control("peersim.transport.KingParser", |p, s| {
        Ok(Box::new(transport::KingParser::new(p, s)?))
    });
    r.control("peersim.transport.TriangularMatrixParser", |p, s| {
        Ok(Box::new(transport::TriangularMatrixParser::new(p, s)?))
    });
}
